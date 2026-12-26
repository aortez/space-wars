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

    // Verify ROM `$DF96` / `$DEBD` classification.
    assert_eq!(smb::classify_metatile(0x5f), SmbTileKind::Empty);
    assert_eq!(smb::classify_metatile(0x60), SmbTileKind::Empty);
    assert_eq!(smb::classify_metatile(0x54), SmbTileKind::Solid);
    assert_eq!(smb::classify_metatile(0x67), SmbTileKind::Solid);
    assert_eq!(smb::classify_metatile(0x26), SmbTileKind::Empty);
    assert_eq!(smb::classify_metatile(0x6e), SmbTileKind::Empty);
    assert_eq!(smb::classify_metatile(0xc2), SmbTileKind::Coin);
    assert_eq!(smb::classify_metatile(0xc3), SmbTileKind::Coin);
    assert_eq!(smb::classify_metatile(0x24), SmbTileKind::Goal);
    assert_eq!(smb::classify_metatile(0xc5), SmbTileKind::Goal);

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

    // Climbing a vine sets `$001d = 3` while `$000e` stays `0x08` -> must NOT clear!
    ram[0x001d] = 3;
    let p_vine = adapter.update_from_ram(&ram, 90);
    assert_eq!(
        p_vine.outcome, None,
        "vine climb ($001d=3, $000e=0x08) must not falsely clear the level"
    );

    // Touch flagpole (`$000e = 0x04`, `$001d = 3`) -> Exited!
    ram[0x000e] = 0x04;
    let p_clear = adapter.update_from_ram(&ram, 120);
    assert_eq!(p_clear.outcome, Some(ClockDuckOutcome::Exited));

    // Separate run: fall into pit ($00b5 = 2) -> Fell!
    let mut pit_adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
    ram[0x000e] = 0x08;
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
fn smb_world1_gauntlet_tracks_all_four_levels_without_double_offset_or_warp_cheese() {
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

    let mut adapter = SmbAdapter::new(NesSmbCoursePattern::SmbWorld1);
    let _ = adapter.update_from_ram(&ram, 1);

    // Reach end of World 1-1 (`x = 3160`).
    ram[0x006d] = (3160 / 256) as u8;
    ram[0x0086] = (3160 % 256) as u8;
    let p_end_1_1 = adapter.update_from_ram(&ram, 100);
    assert_eq!(p_end_1_1.outcome, None);

    // Simulate 400 frames of flagpole slide, castle walk, and World 1-2 title card
    // (exceeding the 300-frame stall threshold while `is_ram_gameplay_active` is false).
    ram[0x000e] = 0x04;
    ram[0x001d] = 3;
    for t in 101..=350 {
        let p = adapter.update_from_ram(&ram, t);
        assert_eq!(
            p.outcome, None,
            "SmbWorld1 must not clear or stall during 1-1 flagpole/castle"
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
            "SmbWorld1 must not stall during 1-2 title card"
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

    // Clear 1-2 (level 2/4) -> still ongoing.
    ram[0x000e] = 0x04;
    assert_eq!(adapter.update_from_ram(&ram, 700).outcome, None);
    // Advance to 1-3 and clear (level 3/4) -> still ongoing.
    ram[0x0772] = 0;
    ram[0x075c] = 2;
    ram[0x0760] = 3;
    assert_eq!(adapter.update_from_ram(&ram, 750).outcome, None);
    ram[0x0772] = 3;
    ram[0x000e] = 0x08;
    assert_eq!(adapter.update_from_ram(&ram, 760).outcome, None);
    ram[0x000e] = 0x04;
    assert_eq!(adapter.update_from_ram(&ram, 800).outcome, None);

    // Advance to 1-4 castle and touch castle axe (`$0770 = 2`) -> Exited (4/4)!
    ram[0x0772] = 0;
    ram[0x075c] = 3;
    ram[0x0760] = 4;
    assert_eq!(adapter.update_from_ram(&ram, 850).outcome, None);
    ram[0x0772] = 3;
    ram[0x000e] = 0x08;
    assert_eq!(adapter.update_from_ram(&ram, 860).outcome, None);
    ram[0x0770] = 2; // Victory / castle axe
    let p_clear = adapter.update_from_ram(&ram, 900);
    assert_eq!(p_clear.outcome, Some(ClockDuckOutcome::Exited));

    // Warp-zone guard: jumping from 1-2 to World 3-1 via warp pipe immediately fails
    // instead of crediting a clear or allowing 3-1/3-2 clears to complete SmbWorld1.
    let mut warp_ram = [0_u8; 0x800];
    warp_ram[0x000e] = 0x08;
    warp_ram[0x00b5] = 1;
    warp_ram[0x075a] = 2;
    warp_ram[0x075f] = 0; // World 1-2
    warp_ram[0x075c] = 1;
    warp_ram[0x0770] = 1;
    warp_ram[0x0772] = 3;
    let mut warp_adapter = SmbAdapter::new(NesSmbCoursePattern::SmbWorld1);
    warp_adapter.reset_from_ram(&warp_ram);
    assert_eq!(warp_adapter.update_from_ram(&warp_ram, 1).outcome, None);
    warp_ram[0x075f] = 2; // World 3-1 via warp pipe
    warp_ram[0x075c] = 0;
    assert_eq!(
        warp_adapter.update_from_ram(&warp_ram, 2).outcome,
        Some(ClockDuckOutcome::Fell),
        "warp jump must disqualify SmbWorld1 immediately"
    );
    // Even subsequent flagpoles on 3-1 / 3-2 cannot turn a warped run into Exited.
    warp_ram[0x000e] = 0x04;
    assert_eq!(
        warp_adapter.update_from_ram(&warp_ram, 3).outcome,
        Some(ClockDuckOutcome::Fell)
    );

    // Standalone Smb1_2 also disallows warp pipes (must reach 1-2 flagpole instead).
    let mut warp12_ram = [0_u8; 0x800];
    warp12_ram[0x000e] = 0x08;
    warp12_ram[0x00b5] = 1;
    warp12_ram[0x075a] = 2;
    warp12_ram[0x075f] = 0; // World 1-2
    warp12_ram[0x075c] = 1;
    warp12_ram[0x0770] = 1;
    warp12_ram[0x0772] = 3;
    let mut warp12 = SmbAdapter::new(NesSmbCoursePattern::Smb1_2);
    warp12.reset_from_ram(&warp12_ram);
    assert_eq!(warp12.update_from_ram(&warp12_ram, 1).outcome, None);
    warp12_ram[0x075f] = 1; // World 2-1 via warp pipe
    warp12_ram[0x075c] = 0;
    assert_eq!(
        warp12.update_from_ram(&warp12_ram, 2).outcome,
        Some(ClockDuckOutcome::Fell),
        "warp pipe in standalone Smb1_2 must fail rather than clear"
    );
}

static ROM_SLOT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn smb_controls_and_case_serde_and_rom_detection_work() {
    let _rom_guard = ROM_SLOT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
    SmbAdapter::new(NesSmbCoursePattern::Smb1_4)
        .encode_ram_into(&ram, 390, CreatureControls::default(), &mut obs_t1)
        .unwrap();
    SmbAdapter::new(NesSmbCoursePattern::SmbWorld1)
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
    let _rom_guard = ROM_SLOT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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

    // SMB World 1 gauntlet (4 levels, ~25 checkpoints), 1 case clearing 2 levels (12.5 checkpoints, 0 exits) -> ~50%.
    let smb_w1_pct = continuous_progress_percent_from_terms(
        CreatureTask::NesSmb,
        1,
        Some(4),
        &[CoursePattern::NesSmb(NesSmbCoursePattern::SmbWorld1)],
        true,
        [0.0, 12.0, 0.0, 0.0, 500.0, 3000.0],
        1.0,
    );
    assert!(
        (smb_w1_pct - 50.0).abs() < 0.5,
        "SmbWorld1 halfway through World 1 with 0 exits must report ~50%, got {smb_w1_pct:.2}%"
    );
}

#[test]
fn tile_grid_with_dynamic_boxes_matches_full_box_encoder() {
    use super::polar::{
        MAX_TILE_GRID_ROWS, NesSelfState, SolidBox, TileGrid, encode_observation,
        encode_tile_grid_with_boxes_observation,
    };
    use engine_core::Vec2;

    // Static ground row + a horizontal moving lift + a vertical elevator.
    let mut solid_rows = [0_u32; MAX_TILE_GRID_ROWS];
    let mut all_boxes = Vec::new();
    for c in 0..8 {
        if c == 3 || c == 4 {
            continue; // pit under the moving lift
        }
        solid_rows[0] |= 1_u32 << c;
        all_boxes.push(SolidBox {
            min_x: c as f32 * 16.0,
            min_y: 0.0,
            max_x: (c + 1) as f32 * 16.0,
            max_y: 16.0,
            vx: 0.0,
            vy: 0.0,
        });
    }
    let dynamic_lifts = [
        SolidBox {
            min_x: 44.0,
            min_y: 28.0,
            max_x: 92.0,
            max_y: 41.0,
            vx: 45.0,
            vy: 0.0,
        },
        SolidBox {
            min_x: 100.0,
            min_y: 52.0,
            max_x: 132.0,
            max_y: 65.0,
            vx: 0.0,
            vy: -30.0,
        },
    ];
    all_boxes.extend_from_slice(&dynamic_lifts);
    let grid = TileGrid {
        origin_x: 0.0,
        origin_y: 0.0,
        tile_size: 16.0,
        cols: 8,
        rows: 6,
        solid_rows,
    };
    let state = NesSelfState {
        origin: Vec2::new(62.0, 56.0),
        velocity: Vec2::new(20.0, -5.0),
        goal: Vec2::new(200.0, 56.0),
        goal_velocity: Vec2::ZERO,
        gravity: Vec2::new(0.0, -512.0),
        remaining_seconds: 120.0,
        health_fraction: 0.5,
        grounded: false,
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
    let mut obs_ref = CreatureObservation::default();
    let mut obs_fast = CreatureObservation::default();
    encode_observation(&state, &all_boxes, &[], &mut obs_ref).unwrap();
    encode_tile_grid_with_boxes_observation(&state, &grid, &dynamic_lifts, &[], &mut obs_fast)
        .unwrap();

    assert_eq!(obs_ref.geometry.cells, obs_fast.geometry.cells);
    for (i, (r_ref, r_fast)) in obs_ref
        .geometry
        .rays
        .iter()
        .zip(obs_fast.geometry.rays.iter())
        .enumerate()
    {
        for c in 0..4 {
            assert!(
                (r_ref[c] - r_fast[c]).abs() < 1e-4,
                "ray {i} channel {c} mismatch: ref={} fast={}",
                r_ref[c],
                r_fast[c]
            );
        }
    }
    for c in 0..6 {
        assert!(
            (obs_ref.geometry.nearest[c] - obs_fast.geometry.nearest[c]).abs() < 1e-4,
            "nearest channel {c} mismatch: ref={} fast={}",
            obs_ref.geometry.nearest[c],
            obs_fast.geometry.nearest[c]
        );
    }
    // Nearest surface must be the horizontal moving lift right underneath Mario, carrying its +45 vx.
    assert!(obs_fast.geometry.nearest[0] > 0.5);
    assert!(
        obs_fast.geometry.nearest[4] > 0.0,
        "expected positive relative vx from moving lift"
    );
}

#[test]
fn smb_full_game_mechanics_lifts_firebars_bullets_bowser_hammers_water_and_axe() {
    let mut ram = [0_u8; 0x800];
    ram[0x000e] = 0x08;
    ram[0x006d] = 0;
    ram[0x0086] = 64; // Mario world X = 72, Y = 176 -> world center Y = 40
    ram[0x00b5] = 1;
    ram[0x00ce] = 176;
    ram[0x071a] = 0;
    ram[0x071c] = 0;
    ram[0x0725] = 1; // loader head at col 16 (full visible screen fresh)
    ram[0x0726] = 0;
    ram[0x0770] = 1;
    ram[0x0772] = 3;

    // Place castle axe ($C5) at col 14, row 9.
    ram[0x0500 + 9 * 16 + 14] = 0xc5;

    // Slot 0: Horizontal moving platform (`0x28`) right beneath Mario at x=56..104, y=208 (world 19..32),
    // with `$0058 = +12` (+45 px/s) and `$00A0 = 3` (ramp phase byte — must NOT be read as vertical speed!).
    ram[0x000f] = 1;
    ram[0x0016] = 0x28;
    ram[0x006e] = 0;
    ram[0x0087] = 56;
    ram[0x00b6] = 1;
    ram[0x00cf] = 208;
    ram[0x0058] = 12;
    ram[0x00a0] = 3;
    ram[0x049a] = 6; // 48x13 wide lift

    // Slot 1: 12-ball rotating firebar (`0x1F`) at x=144, y=160, phase=8 (pointing east), speed=40.
    ram[0x0010] = 1;
    ram[0x0017] = 0x1f;
    ram[0x006f] = 0;
    ram[0x0088] = 144;
    ram[0x00b7] = 1;
    ram[0x00d0] = 160;
    ram[0x00a1] = 8;
    ram[0x0389] = 40;
    ram[0x0035] = 0;

    // Slot 2: Duplicate firebar OAM owner (`active = 0x81`) must be skipped.
    ram[0x0011] = 0x81;
    ram[0x0018] = 0x1f;
    ram[0x0089] = 144;
    ram[0x00b8] = 1;
    ram[0x00d1] = 160;

    // Slot 3: Bullet Bill (`0x33`) moving left at x=120, y=176.
    ram[0x0012] = 1;
    ram[0x0019] = 0x33;
    ram[0x008a] = 120;
    ram[0x00b9] = 1;
    ram[0x00d2] = 176;
    ram[0x005b] = (-24_i8) as u8;
    ram[0x049d] = 3;

    // Slot 4: Bowser rear linked body (`0x2D`, `active = 0x80`) must still be surfaced!
    ram[0x0013] = 0x80;
    ram[0x001a] = 0x2d;
    ram[0x008b] = 192;
    ram[0x00ba] = 1;
    ram[0x00d3] = 176;
    ram[0x049e] = 11;

    // Misc slot 0: Flying Hammer Bro / Bowser hammer (`$002A = 0x81`).
    ram[0x002a] = 0x81;
    ram[0x007a] = 0;
    ram[0x0093] = 96;
    ram[0x00c2] = 1;
    ram[0x00db] = 160;
    ram[0x0064] = (-16_i8) as u8;
    ram[0x00ac] = 2;

    // Dry Cannon record at `$046B` must NOT emit a whirlpool when `$0704 == 0`.
    ram[0x046b] = 1;
    ram[0x0471] = 10;
    ram[0x0477] = 32;

    let adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_4);
    let mut obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 50, CreatureControls::default(), &mut obs)
        .unwrap();

    // Moving lift (`0x28`) appears as nearest solid below Mario with vx > 0 and vy == 0!
    assert!(obs.geometry.nearest[0] > 0.5);
    assert!(
        obs.geometry.nearest[4] > 0.0,
        "expected horizontal lift vx > 0"
    );
    assert!(
        obs.geometry.nearest[5].abs() < 1e-5,
        "horizontal lift ramp phase byte $00A0 must not produce vertical velocity"
    );
    // Castle axe surfaced as ClockExit.
    assert!(
        obs.objects
            .iter()
            .any(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5),
        "castle axe ($C5) must appear as ClockExit"
    );
    // Hazards present: 5 firebar beads (duplicate skipped) + Bullet Bill + Bowser rear + Hammer = 8!
    let hazard_count = obs
        .objects
        .iter()
        .filter(|r| r[0] > 0.5 && r[ObjectKind::OtherSolid as usize] > 0.5 && r[16] > 0.5)
        .count();
    assert_eq!(
        hazard_count, 8,
        "expected 5 firebar beads + Bullet Bill + Bowser rear + hammer (8 hazards, no dry whirlpool)"
    );

    // Enable underwater swimming (`$0704 = 1`) with an in-view whirlpool at x=128..160.
    ram[0x0704] = 1;
    ram[0x046b] = 0; // clear cannon at page 1
    ram[0x046c] = 1; // whirlpool at x = 256 + 0 = 256 (within cam_x + 320)
    ram[0x0472] = 0;
    ram[0x0478] = 32;
    let mut water_obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 51, CreatureControls::default(), &mut water_obs)
        .unwrap();
    assert!(
        water_obs.self_goal[12].abs() < obs.self_goal[12].abs(),
        "underwater gravity magnitude must be gentler than dry gravity"
    );
    assert!(
        water_obs.self_goal[22] < obs.self_goal[22],
        "underwater top speed must be lower than dry top speed"
    );
    let water_hazards = water_obs
        .objects
        .iter()
        .filter(|r| r[0] > 0.5 && r[ObjectKind::OtherSolid as usize] > 0.5 && r[16] > 0.5)
        .count();
    assert_eq!(
        water_hazards, 9,
        "underwater whirlpool must add 1 hazard marker when $0704 != 0"
    );
}

#[test]
fn smb_maze_rewind_does_not_reset_stall_and_all_32_levels_map_cleanly() {
    // Verify `level_area_slot` across all 32 starts (pipe worlds 1, 2, 4, 7 vs direct 3, 5, 6, 8).
    for world in 1..=8_u8 {
        let pipe = matches!(world, 1 | 2 | 4 | 7);
        for level in 1..=4_u8 {
            let expected = if pipe && level > 1 { level } else { level - 1 };
            assert_eq!(smb::level_area_slot(world, level), Some(expected));
        }
    }
    assert_eq!(smb::level_area_slot(0, 1), None);
    assert_eq!(smb::level_area_slot(9, 1), None);
    assert_eq!(smb::level_area_slot(1, 5), None);

    // Verify `SmbFullGame` covers all 32 distinct `(world, level)` starts across sampled seeds.
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..512_u64 {
        seen.insert(NesSmbCoursePattern::SmbFullGame.start_level(seed));
    }
    assert_eq!(seen.len(), 32);

    // Verify mixed-pattern training & qualification generators reach all 32 levels
    // (no parity lock between `seed % mix.len()` and `start_level(seed)`).
    let all_mix: Vec<CoursePattern> = NesSmbCoursePattern::ALL
        .iter()
        .copied()
        .map(CoursePattern::NesSmb)
        .collect();
    let mut train_levels = std::collections::BTreeSet::new();
    let mut water_levels = std::collections::BTreeSet::new();
    let mut w2_levels = std::collections::BTreeSet::new();
    let mut mid_levels = std::collections::BTreeSet::new();
    let mut late_levels = std::collections::BTreeSet::new();
    for generation in 0..200_u64 {
        for pair in
            crate::creature_task::training_cases(CreatureTask::NesSmb, 7, generation, &all_mix, 10)
                .unwrap()
        {
            let [CreatureCase::NesSmb(a), CreatureCase::NesSmb(b)] = pair else {
                panic!("expected NesSmb cases");
            };
            assert_eq!(
                a.start_level(),
                b.start_level(),
                "paired timing variants must play the exact same level"
            );
            let lvl = a.start_level();
            train_levels.insert(lvl);
            match a.pattern {
                NesSmbCoursePattern::SmbWater => {
                    water_levels.insert(lvl);
                }
                NesSmbCoursePattern::SmbWorld2 => {
                    w2_levels.insert(lvl);
                }
                NesSmbCoursePattern::SmbMidGame => {
                    mid_levels.insert(lvl);
                }
                NesSmbCoursePattern::SmbLateGame => {
                    late_levels.insert(lvl);
                }
                _ => {}
            }
        }
    }
    assert_eq!(
        train_levels.len(),
        32,
        "10-pattern training mix must cover all 32 starts"
    );
    assert_eq!(
        water_levels.len(),
        2,
        "SmbWater in 10-pattern mix must cover both 2-2 and 7-2"
    );
    assert_eq!(
        w2_levels.len(),
        4,
        "SmbWorld2 in 10-pattern mix must cover all 4 World 2 levels"
    );
    assert_eq!(
        mid_levels.len(),
        12,
        "SmbMidGame in 10-pattern mix must cover all 12 Worlds 3–5 levels"
    );
    assert_eq!(
        late_levels.len(),
        12,
        "SmbLateGame in 10-pattern mix must cover all 12 Worlds 6–8 levels"
    );

    let mut qual_levels = std::collections::BTreeSet::new();
    for [a, _] in
        crate::creature_task::qualification_cases(CreatureTask::NesSmb, 1, 2_000, &all_mix)
    {
        if let CreatureCase::NesSmb(c) = a {
            qual_levels.insert(c.start_level());
        }
    }
    assert_eq!(
        qual_levels.len(),
        32,
        "qualification mix must cover all 32 starts"
    );

    // Verify `TrainerConfig::nes_smb` scales to 100 pop, 4 islands, 6 cases/gen.
    let cfg = TrainerConfig::nes_smb(None);
    assert_eq!(cfg.population, 100);
    assert_eq!(cfg.islands, 4);
    assert_eq!(cfg.cases_per_generation, 6);
    assert!(cfg.auto_curriculum);
    assert!(cfg.validate().is_ok());

    // Verify all 10 curriculum tiers round-trip through tier index and slug parsing.
    assert_eq!(NesSmbCoursePattern::CURRICULUM.len(), 10);
    for (idx, &pattern) in NesSmbCoursePattern::CURRICULUM.iter().enumerate() {
        assert_eq!(pattern.tier(), idx as u8);
        assert_eq!(NesSmbCoursePattern::from_tier(idx as u8), Some(pattern));
        assert_eq!(
            NesSmbCoursePattern::parse_slug(pattern.slug()),
            Some(pattern)
        );
    }

    // Castle maze rewind (`-1024 px` during active gameplay) must NOT reset the stall anchor,
    // so looping a wrong castle path times out cleanly instead of running forever.
    let mut ram = [0_u8; 0x800];
    ram[0x000e] = 0x08;
    ram[0x00b5] = 1;
    ram[0x075a] = 2;
    ram[0x075f] = 3; // World 4-4
    ram[0x075c] = 3;
    ram[0x0770] = 1;
    ram[0x0772] = 3;

    let mut adapter = SmbAdapter::new(NesSmbCoursePattern::SmbMidGame);
    ram[0x006d] = 0;
    ram[0x0086] = 40;
    adapter.reset_from_ram(&ram);
    let x_high = 1600_u32;
    ram[0x006d] = (x_high / 256) as u8;
    ram[0x0086] = (x_high % 256) as u8;
    assert_eq!(adapter.update_from_ram(&ram, 1).outcome, None);

    // Rewind 1024 px in-play (`$C08C`) and keep looping below `x_high` for 305 ticks -> TimedOut!
    let mut timed_out = false;
    for step in 0..305_u32 {
        let x = (x_high - 1024) + (step * 2).min(900);
        ram[0x006d] = (x / 256) as u8;
        ram[0x0086] = (x % 256) as u8;
        if let Some(ClockDuckOutcome::TimedOut) =
            adapter.update_from_ram(&ram, 2 + u64::from(step)).outcome
        {
            timed_out = true;
            break;
        }
    }
    assert!(
        timed_out,
        "in-play castle maze rewind loop must time out via stall cutoff"
    );
}

#[test]
fn smb_4_4_maze_rewind_across_page_zero_keeps_honest_progress_and_vision() {
    let mut ram = [0_u8; 0x800];
    ram[0x000e] = 0x08;
    ram[0x00b5] = 1;
    ram[0x00ce] = 176;
    ram[0x075a] = 2;
    ram[0x075f] = 3; // World 4-4
    ram[0x075c] = 3;
    ram[0x0770] = 1;
    ram[0x0772] = 3;

    // Start at x = 40, advance to x = 1,018 (~1.91 checkpoints).
    ram[0x006d] = 0;
    ram[0x0086] = 40;
    let mut adapter = SmbAdapter::new(NesSmbCoursePattern::SmbFullGame);
    adapter.reset_from_ram(&ram);
    let mut x = 40_u16;
    for t in 1..=326_u64 {
        x = (x + 3).min(1_018);
        ram[0x006d] = (x >> 8) as u8;
        ram[0x0086] = x as u8;
        let p = adapter.update_from_ram(&ram, t);
        assert_eq!(p.outcome, None);
    }
    let before_rewind = adapter.update_from_ram(&ram, 327);
    assert_eq!(before_rewind.crossings, 1);

    // `$C08C` subtracts 1,024 px: `1,018 -> 65,532` (page 0xFF, lo 0xFC), then walks across
    // `65,535 -> 0 -> 194` while camera wraps `65,420 -> 65,424 -> 83`.
    ram[0x006d] = 0xff;
    ram[0x0086] = 0xfc;
    let p_rewound = adapter.update_from_ram(&ram, 328);
    assert_eq!(
        p_rewound.crossings, 1,
        "page-0 maze rewind must never jump to 127 checkpoints"
    );
    assert_eq!(p_rewound.outcome, None);

    // At tick 329: Mario wrapped to `x = 0` while camera is still at `65,424` (`0xFF90`).
    // Populate solid floor along row 12 in both ring pages and loader head at page 1 (`+23 cols`).
    ram[0x006d] = 0x00;
    ram[0x0086] = 0x00;
    ram[0x071a] = 0xff;
    ram[0x071c] = 0x90;
    ram[0x0725] = 0x01;
    ram[0x0726] = 0x00;
    for page in 0..2 {
        for col in 0..16 {
            ram[0x0500 + page * (16 * 13) + 12 * 16 + col] = 0x54;
        }
    }
    let mut obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 329, CreatureControls::default(), &mut obs)
        .unwrap();
    assert!(
        obs.geometry.cells.iter().any(|c| c[1] > 0.0),
        "polar cells must stay populated when Mario and camera straddle page 0"
    );
    assert!(
        obs.geometry.rays.iter().any(|r| r[0] > 0.5),
        "depth rays must stay populated when Mario and camera straddle page 0"
    );

    // Continuing forward from `x = 0` to `x = 194` stays below the pre-rewind anchor (`1,018`)
    // and times out cleanly without inflating checkpoints.
    let mut final_prog = p_rewound;
    for step in 0..305_u16 {
        let wx = step.min(194);
        ram[0x006d] = (wx >> 8) as u8;
        ram[0x0086] = wx as u8;
        final_prog = adapter.update_from_ram(&ram, 330 + u64::from(step));
        if final_prog.outcome.is_some() {
            break;
        }
    }
    assert_eq!(final_prog.outcome, Some(ClockDuckOutcome::TimedOut));
    assert_eq!(final_prog.crossings, 1);
}

#[test]
fn smb_small_elevators_emit_both_platforms_and_patrol_lift_tracks_both_directions() {
    use engine_rapier::world::polar::policy::SPEED_SCALE;

    let speed_norm = SPEED_SCALE * smb::SMB_BODY_LENGTH_PX;
    let adapter = SmbAdapter::new(NesSmbCoursePattern::SmbWorld2);

    // 1. Small elevator `$2C` at X=144, Y=0 (`y_hi=1`) has a second platform at `Y = 0 + 128 = 128`.
    // Place Mario right above the second platform (feet at screen Y = 128 => `$00CE = 96`).
    let mut ram = [0_u8; 0x800];
    ram[0x000e] = 0x08;
    ram[0x0086] = 152;
    ram[0x00b5] = 1;
    ram[0x00ce] = 96; // Small Mario center Y = 96 + 24 = 120 -> world Y = 120; lift top = 240 - 128 = 112 (8 px below!)
    ram[0x0770] = 1;
    ram[0x0772] = 3;

    ram[0x000f] = 1;
    ram[0x0016] = 0x2c;
    ram[0x0087] = 144;
    ram[0x00b6] = 1;
    ram[0x00cf] = 0; // first platform at top (`y=0`), second at `y=128`!
    ram[0x00a0] = 1; // moving down +1 px/frame = -60 px/s in world Y-up
    ram[0x049a] = 5; // 32x13 lift

    let mut obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 10, CreatureControls::default(), &mut obs)
        .unwrap();
    assert!(
        obs.geometry.nearest[0] > 0.5,
        "second `$2C` platform at y=128 must be visible"
    );
    let nearest_dist_px = obs.geometry.nearest[1]
        * engine_rapier::world::polar::policy::DISTANCE_SCALE
        * smb::SMB_BODY_LENGTH_PX;
    assert!(
        (nearest_dist_px - 8.0).abs() < 0.5,
        "expected Mario 8 px above second `$2C` platform, got {nearest_dist_px} px"
    );
    assert!(
        (obs.geometry.nearest[5] - (-60.0 / speed_norm)).abs() < 1e-4,
        "expected -60 px/s vertical velocity on `$2C`, got {}",
        obs.geometry.nearest[5] * speed_norm
    );

    // 2. Horizontal patrol lift `$28` with `$0058 = 0x08` (`30 px/s`):
    // `$00A0 = 0x00` (bit 1 clear) moves WEST (`-30 px/s`); `$00A0 = 0x02` (bit 1 set) moves EAST (`+30 px/s`).
    ram[0x0016] = 0x28;
    ram[0x00cf] = 128;
    ram[0x0058] = 0x08;
    ram[0x00a0] = 0x00;
    ram[0x049a] = 6; // 48x13 lift
    adapter
        .encode_ram_into(&ram, 11, CreatureControls::default(), &mut obs)
        .unwrap();
    assert!(
        (obs.geometry.nearest[4] - (-30.0 / speed_norm)).abs() < 1e-4,
        "expected -30 px/s westbound `$28` lift, got {}",
        obs.geometry.nearest[4] * speed_norm
    );
    assert!(obs.geometry.nearest[5].abs() < 1e-5);

    ram[0x00a0] = 0x02;
    adapter
        .encode_ram_into(&ram, 12, CreatureControls::default(), &mut obs)
        .unwrap();
    assert!(
        (obs.geometry.nearest[4] - (30.0 / speed_norm)).abs() < 1e-4,
        "expected +30 px/s eastbound `$28` lift, got {}",
        obs.geometry.nearest[4] * speed_norm
    );
}

#[test]
fn smb_enemy_specific_velocities_held_hammers_and_water_speed_match_rom() {
    use engine_rapier::world::polar::policy::SPEED_SCALE;

    let speed_norm = SPEED_SCALE * smb::SMB_BODY_LENGTH_PX;
    let adapter = SmbAdapter::new(NesSmbCoursePattern::SmbFullGame);

    let find_only_hazard_vel = |ram: &[u8]| -> (f32, f32) {
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(ram, 20, CreatureControls::default(), &mut obs)
            .unwrap();
        let rows: Vec<_> = obs
            .objects
            .iter()
            .filter(|r| r[0] > 0.5 && r[ObjectKind::OtherSolid as usize] > 0.5 && r[16] > 0.5)
            .collect();
        assert_eq!(rows.len(), 1, "expected exactly 1 hazard row");
        // Object motion starts at index 7 (`rel_x=7, rel_y=8, rel_vx=9, rel_vy=10`).
        (rows[0][9] * speed_norm, rows[0][10] * speed_norm)
    };

    let base_ram = || {
        let mut ram = [0_u8; 0x800];
        ram[0x000e] = 0x08;
        ram[0x0086] = 64;
        ram[0x00b5] = 1;
        ram[0x00ce] = 176;
        ram[0x0770] = 1;
        ram[0x0772] = 3;
        ram
    };

    // 1. Bowser flame `$15`: real `-75 px/s` normal (`-82.5` hard), `0` vy at target height,
    // ignoring reused `$0058=$70` / `$00A0=$0A`.
    let mut ram = base_ram();
    ram[0x000f] = 1;
    ram[0x0016] = 0x15;
    ram[0x0087] = 140;
    ram[0x00b6] = 1;
    ram[0x00cf] = 0x80; // matches target `[0x90, 0x80, 0x70, 0x90][1]`
    ram[0x0417] = 1;
    ram[0x0058] = 0x70;
    ram[0x00a0] = 0x0a;
    let (vx, vy) = find_only_hazard_vel(&ram);
    assert!(
        (vx - (-75.0)).abs() < 1e-3 && vy.abs() < 1e-3,
        "flame normal: ({vx}, {vy})"
    );
    ram[0x06cc] = 1; // hard mode
    let (vx_h, _) = find_only_hazard_vel(&ram);
    assert!((vx_h - (-82.5)).abs() < 1e-3, "flame hard: {vx_h}");

    // 2. Bowser linked rear `$2D` (`active = 0x80 | 0`) copies front slot 0's `vy`,
    // ignoring stale rear `$00A1 = 0x1A` (which previously decoded to `-1,560 px/s`).
    let mut ram = base_ram();
    ram[0x000f] = 1;
    ram[0x0016] = 0x2d;
    ram[0x0087] = 160;
    ram[0x00b6] = 1;
    ram[0x00cf] = 160;
    ram[0x00a0] = 0; // front stationary vertically
    ram[0x0365] = 0xff; // walking west -15 px/s
    ram[0x0010] = 0x80; // rear linked to front slot 0
    ram[0x0017] = 0x2d;
    ram[0x0088] = 176;
    ram[0x00b7] = 1;
    ram[0x00d0] = 168;
    ram[0x00a1] = 0x1a; // stale garbage byte on rear slot!
    let mut obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 21, CreatureControls::default(), &mut obs)
        .unwrap();
    let bowser_rows: Vec<_> = obs
        .objects
        .iter()
        .filter(|r| r[0] > 0.5 && r[ObjectKind::OtherSolid as usize] > 0.5 && r[16] > 0.5)
        .collect();
    assert_eq!(bowser_rows.len(), 2);
    for row in bowser_rows {
        assert!((row[9] * speed_norm - (-15.0)).abs() < 1e-3);
        assert!(
            (row[10] * speed_norm).abs() < 1e-3,
            "rear Bowser must not read stale $00A1"
        );
    }

    // 3. Bullet Bill `$33`: pure horizontal (`-90 px/s`), `vy = 0` despite `$00A0 = 1`.
    let mut ram = base_ram();
    ram[0x000f] = 1;
    ram[0x0016] = 0x33;
    ram[0x0087] = 150;
    ram[0x00b6] = 1;
    ram[0x00cf] = 168;
    ram[0x0058] = 0xe8; // -24/16 px/frame = -90 px/s
    ram[0x00a0] = 1;
    let (vx, vy) = find_only_hazard_vel(&ram);
    assert!(
        (vx - (-90.0)).abs() < 1e-3 && vy.abs() < 1e-3,
        "Bullet Bill: ({vx}, {vy})"
    );

    // 4. Blooper `$07`: lunging west (`motion=1, force=1, facing=2, phase=0` -> `(-60, +60) px/s`),
    // then floating down (`phase=2` -> `(0, -30) px/s`).
    let mut ram = base_ram();
    ram[0x000f] = 1;
    ram[0x0016] = 0x07;
    ram[0x0087] = 140;
    ram[0x00b6] = 1;
    ram[0x00cf] = 120;
    ram[0x0046] = 2; // west
    ram[0x0058] = 1;
    ram[0x0434] = 1;
    ram[0x00a0] = 0;
    let (vx, vy) = find_only_hazard_vel(&ram);
    assert!(
        (vx - (-60.0)).abs() < 1e-3 && (vy - 60.0).abs() < 1e-3,
        "Blooper lunge: ({vx}, {vy})"
    );
    ram[0x00a0] = 2; // float down
    let (vx2, vy2) = find_only_hazard_vel(&ram);
    assert!(
        vx2.abs() < 1e-3 && (vy2 - (-30.0)).abs() < 1e-3,
        "Blooper sink: ({vx2}, {vy2})"
    );

    // 5. Held hammer (`$002A = 0x8F`) must NOT emit as flying hazard; released (`0x81`) MUST.
    let mut ram = base_ram();
    ram[0x002a] = 0x8f; // carried in wind-up
    ram[0x0093] = 120;
    ram[0x00c2] = 1;
    ram[0x00db] = 150;
    ram[0x0064] = 0x70; // uninitialized garbage speed
    adapter
        .encode_ram_into(&ram, 22, CreatureControls::default(), &mut obs)
        .unwrap();
    assert!(
        obs.objects.iter().all(|r| r[0] < 0.5),
        "carried wind-up hammer ($8F) must not emit as a flying hazard"
    );
    ram[0x002a] = 0x81; // released
    ram[0x0064] = 0xf0; // -16/16 = -60 px/s
    ram[0x00ac] = 0xfe; // -2 px/frame down = +120 px/s up
    let (hvx, hvy) = find_only_hazard_vel(&ram);
    assert!((hvx - (-60.0)).abs() < 1e-3 && (hvy - 120.0).abs() < 1e-3);

    // 6. Underwater top speed (`$0704 = 1`) must match live `90 px/s` (`$0057 = $18`).
    let mut water_ram = base_ram();
    water_ram[0x0704] = 1;
    adapter
        .encode_ram_into(&water_ram, 23, CreatureControls::default(), &mut obs)
        .unwrap();
    assert!(
        (obs.self_goal[22] - (90.0 / speed_norm)).abs() < 1e-4,
        "expected underwater top_speed=90 px/s, got {}",
        obs.self_goal[22] * speed_norm
    );
}

#[test]
fn tile_grid_with_dynamic_boxes_matches_reference_on_shared_top_edge() {
    use super::polar::{
        MAX_TILE_GRID_ROWS, NesSelfState, SolidBox, TileGrid, encode_observation,
        encode_tile_grid_with_boxes_observation,
    };
    use engine_core::Vec2;

    // Exact shared-top-edge case: static tile [112,128]x[48,64] + moving lift [104,136]x[51,64].
    let mut solid_rows = [0_u32; MAX_TILE_GRID_ROWS];
    solid_rows[3] = 1_u32 << 7; // col 7 -> [112,128], row 3 -> [48,64]
    let grid = TileGrid {
        origin_x: 0.0,
        origin_y: 0.0,
        tile_size: 16.0,
        cols: 16,
        rows: 8,
        solid_rows,
    };
    let lift = SolidBox {
        min_x: 104.0,
        min_y: 51.0,
        max_x: 136.0,
        max_y: 64.0,
        vx: 0.0,
        vy: -60.0,
    };
    let all_boxes = [
        SolidBox {
            min_x: 112.0,
            min_y: 48.0,
            max_x: 128.0,
            max_y: 64.0,
            vx: 0.0,
            vy: 0.0,
        },
        lift,
    ];
    let state = NesSelfState {
        origin: Vec2::new(120.0, 86.0),
        velocity: Vec2::new(90.0, -5.0),
        goal: Vec2::new(240.0, 86.0),
        goal_velocity: Vec2::ZERO,
        gravity: Vec2::new(0.0, -512.0),
        remaining_seconds: 100.0,
        health_fraction: 0.5,
        grounded: false,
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
    let mut obs_ref = CreatureObservation::default();
    let mut obs_fast = CreatureObservation::default();
    encode_observation(&state, &all_boxes, &[], &mut obs_ref).unwrap();
    encode_tile_grid_with_boxes_observation(&state, &grid, &[lift], &[], &mut obs_fast).unwrap();
    for (i, (r_ref, r_fast)) in obs_ref
        .geometry
        .rays
        .iter()
        .zip(obs_fast.geometry.rays.iter())
        .enumerate()
    {
        for c in 0..4 {
            assert!(
                (r_ref[c] - r_fast[c]).abs() < 1e-4,
                "shared-edge ray {i} ch {c} mismatch: ref={} fast={}",
                r_ref[c],
                r_fast[c]
            );
        }
    }
}

#[test]
fn smb_progress_percent_accounts_for_world1_review_slot() {
    use crate::remote::catalog::continuous_progress_percent_from_terms;

    // Tier 5 (6 cases) always includes 1 SmbWorld1 review slot (25 legs) + 5 single-stage slots (6.25 legs),
    // averaging 9.375 legs/visit rather than 6.25 so half a World 1 review does not inflate progress to 33.3%.
    let t5_pct = continuous_progress_percent_from_terms(
        CreatureTask::NesSmb,
        6,
        Some(5),
        &[CoursePattern::NesSmb(NesSmbCoursePattern::Smb1_1)],
        true,
        [0.0, 12.5, 0.0, 0.0, 0.0, 1500.0],
        0.95,
    );
    assert!(
        t5_pct < 23.0,
        "T5 batch with 12.5 review checkpoints must reflect World 1 review weighting (~22.2%), got {t5_pct:.2}%"
    );
}
