use super::{
    BubbleBobbleAdapter, ContraAdapter, FallingAdapter, NesBubbleBobbleCase, NesContraCase,
    NesEpisode, NesFallingCase, NesSmb2Case, NesSmbCase, Smb2Adapter, SmbAdapter, bubble_bobble,
    contra::{
        self, bg_collision_code as contra_bg_collision_code, discover_contra_rom_in_dir_matching,
        format_rom_identity as format_contra_rom_identity, is_contra_cartridge,
        verify_rom_identity as verify_contra_rom_identity,
    },
    smb::{self, SmbTileKind},
    smb2::{
        self, discover_smb2_rom_in_dir_matching, format_rom_identity as format_smb2_rom_identity,
        is_smb2_cartridge, is_tile_climbable as smb2_is_tile_climbable,
        is_tile_solid_all as smb2_is_tile_solid_all, is_tile_solid_top as smb2_is_tile_solid_top,
        smb2_tile_at, verify_rom_identity as verify_smb2_rom_identity,
    },
};
use crate::{
    creature_task::{CreatureAction, CreatureCase, EpisodeDriver},
    duck_recipe::{self, Reference},
    trainer::{Trainer, TrainerConfig},
};
use engine_common::{
    ClockDuckOutcome, CoursePattern, CreatureTask, NesContraCoursePattern, NesFallingCoursePattern,
    NesSmb2CoursePattern, NesSmbCoursePattern,
    brain_controls::{ContraControls, CreatureControls, Smb2Controls},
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
    let nearest_bl =
        obs.geometry.nearest[1] * (super::polar::NES_SENSOR_RANGE_PX / smb::SMB_BODY_LENGTH_PX);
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
    // so nearest relative Y (`nearest[3]`) must be negative (~ -192 / 288 = -0.67).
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
    assert_eq!(smb::classify_metatile(0x67), SmbTileKind::Spring);
    assert_eq!(smb::classify_metatile(0x68), SmbTileKind::Spring);
    assert_eq!(smb::classify_metatile(0x26), SmbTileKind::Empty);
    assert_eq!(smb::classify_metatile(0x6e), SmbTileKind::Empty);
    assert_eq!(smb::classify_metatile(0xc2), SmbTileKind::Coin);
    assert_eq!(smb::classify_metatile(0xc3), SmbTileKind::Coin);
    assert_eq!(smb::classify_metatile(0x1f), SmbTileKind::ExitPipe);
    assert_eq!(smb::classify_metatile(0x6c), SmbTileKind::ExitPipe);
    assert_eq!(smb::classify_metatile(0x24), SmbTileKind::Goal);
    assert_eq!(smb::classify_metatile(0xc5), SmbTileKind::Axe);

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

#[test]
fn smb_ceiling_warp_zone_corridors_clamp_progress_and_fail_without_blocking_normal_exit() {
    let set_loaded_area = |ram: &mut [u8; 0x800], area_ptr: u8| {
        ram[0x074e] = (area_ptr >> 5) & 0x03;
        ram[0x074f] = area_ptr & 0x1f;
        ram[0x0750] = area_ptr;
    };
    let make_ram = |world: u8, level: u8, area_ptr: u8, x: u16| {
        let mut ram = [0_u8; 0x800];
        ram[0x000e] = 0x08;
        ram[0x00b5] = 1;
        set_loaded_area(&mut ram, area_ptr);
        ram[0x075a] = 2;
        ram[0x075f] = world;
        ram[0x075c] = level;
        ram[0x0760] = 2;
        ram[0x0770] = 1;
        ram[0x0772] = 3;
        ram[0x006d] = (x >> 8) as u8;
        ram[0x0086] = (x & 0xff) as u8;
        ram
    };

    // 1-2 underground (`AreaType=2, AreaAddrsLOffset=0` => `0x40`):
    // SMB1's pipe parser (`$C242`) overwrites `$0750` mid-level with the bonus pipe (`0xC2`)
    // and then the overworld exit pipe destination (`0x25`) while Mario is still underground.
    // The guard reads `$074E/$074F`, so ceiling bypass past x>=2720 still clamps and fails!
    let mut ram = make_ram(0, 1, 0xc0, 40);
    let mut ceiling_runner = SmbAdapter::new(NesSmbCoursePattern::Smb1_2);
    ceiling_runner.reset_from_ram(&ram);
    // Simulate pipe objects scrolling onto screen and clobbering `$0750` mid-level.
    ram[0x0750] = 0xc2;
    ram[0x006d] = (530 >> 8) as u8;
    ram[0x0086] = (530 & 0xff) as u8;
    assert_eq!(ceiling_runner.update_from_ram(&ram, 50).outcome, None);
    ram[0x0750] = 0x25;
    ram[0x006d] = (2674 >> 8) as u8;
    ram[0x0086] = (2674 & 0xff) as u8;
    let at_exit_pipe = ceiling_runner.update_from_ram(&ram, 100);
    assert_eq!(at_exit_pipe.outcome, None);
    assert_eq!(at_exit_pipe.crossings, 5);
    // Stepping past x=2688 before dead-end clamps progress; crossing x=2720 fails immediately.
    ram[0x006d] = (2710 >> 8) as u8;
    ram[0x0086] = (2710 & 0xff) as u8;
    let clamped = ceiling_runner.update_from_ram(&ram, 101);
    assert_eq!(clamped.outcome, None);
    assert_eq!(clamped.crossings, 5);
    assert_eq!(clamped.crossing_cleared, 0);
    ram[0x006d] = (2720 >> 8) as u8;
    ram[0x0086] = (2720 & 0xff) as u8;
    let in_warp_corridor = ceiling_runner.update_from_ram(&ram, 102);
    assert_eq!(
        in_warp_corridor.outcome,
        Some(ClockDuckOutcome::Fell),
        "crossing past 1-2 exit-pipe ceiling wall into Warp Zone must fail immediately even when $0750 was clobbered to 0x25"
    );
    assert_eq!(
        in_warp_corridor.crossing_milli, clamped.crossing_milli,
        "Warp Zone entry must award zero extra progress"
    );

    // Normal 1-2 exit pipe transitions loaded area `$074E/$074F` from 0x40 -> 0x25
    // (overworld flagpole area at x=2872..3161), credits the exit-room transition,
    // and clears cleanly.
    let mut normal_ram = make_ram(0, 1, 0xc0, 40);
    let mut normal = SmbAdapter::new(NesSmbCoursePattern::Smb1_2);
    normal.reset_from_ram(&normal_ram);
    normal_ram[0x0750] = 0x25;
    normal_ram[0x006d] = (2640 >> 8) as u8;
    normal_ram[0x0086] = (2640 & 0xff) as u8;
    let at_mouth = normal.update_from_ram(&normal_ram, 100);
    assert_eq!(at_mouth.outcome, None);
    // Jumping onto the pipe top (`x=2674`) must NOT outscore walking/sprinting up to the mouth (`x=2640`).
    assert_eq!(
        (
            at_exit_pipe.crossings,
            at_exit_pipe.crossing_cleared,
            at_exit_pipe.gap_reached,
            at_exit_pipe.crossing_milli,
        ),
        (
            at_mouth.crossings,
            at_mouth.crossing_cleared,
            at_mouth.gap_reached,
            at_mouth.crossing_milli,
        ),
        "jumping onto top of 1-2 horizontal pipe must earn zero extra progress over floor mouth"
    );
    set_loaded_area(&mut normal_ram, 0x25); // Overworld exit area (1-1 flagpole room on page 11..12)
    normal_ram[0x006d] = (2872 >> 8) as u8;
    normal_ram[0x0086] = (2872 & 0xff) as u8;
    let in_exit_room = normal.update_from_ram(&normal_ram, 140);
    assert_eq!(in_exit_room.outcome, None);
    assert!(
        (
            in_exit_room.crossings,
            in_exit_room.crossing_cleared,
            in_exit_room.crossing_milli
        ) > (
            at_mouth.crossings,
            at_mouth.crossing_cleared,
            at_mouth.crossing_milli
        ),
        "entering 1-2 overworld exit room must strictly outscore staying in underground"
    );
    normal_ram[0x006d] = (3000 >> 8) as u8;
    normal_ram[0x0086] = (3000 & 0xff) as u8;
    let mid_exit_room = normal.update_from_ram(&normal_ram, 170);
    assert!(
        (
            mid_exit_room.crossings,
            mid_exit_room.crossing_cleared,
            mid_exit_room.crossing_milli
        ) > (
            in_exit_room.crossings,
            in_exit_room.crossing_cleared,
            in_exit_room.crossing_milli
        ),
        "advancing across 1-2 overworld exit room toward flagpole must increase progress"
    );
    normal_ram[0x006d] = (3161 >> 8) as u8;
    normal_ram[0x0086] = (3161 & 0xff) as u8;
    normal_ram[0x000e] = 0x04; // Flagpole grab
    assert_eq!(
        normal.update_from_ram(&normal_ram, 200).outcome,
        Some(ClockDuckOutcome::Exited)
    );

    // 4-2 underground (`0x41`) ceiling Warp Zone dead-end at x>=3056 also fails cleanly
    // even after `$0750` is clobbered by the exit pipe object.
    let mut ram42 = make_ram(3, 1, 0x41, 40);
    let mut runner42 = SmbAdapter::new(NesSmbCoursePattern::SmbMidGame);
    runner42.reset_from_ram(&ram42);
    ram42[0x0750] = 0x25;
    ram42[0x006d] = (2976 >> 8) as u8;
    ram42[0x0086] = (2976 & 0xff) as u8;
    let mouth42 = runner42.update_from_ram(&ram42, 100);
    assert_eq!(mouth42.outcome, None);
    ram42[0x006d] = (3010 >> 8) as u8;
    ram42[0x0086] = (3010 & 0xff) as u8;
    let pipe_top42 = runner42.update_from_ram(&ram42, 101);
    assert_eq!(
        (pipe_top42.crossings, pipe_top42.crossing_milli),
        (mouth42.crossings, mouth42.crossing_milli),
        "4-2 pipe-top jump must earn zero extra progress over floor mouth"
    );
    ram42[0x006d] = (3056 >> 8) as u8;
    ram42[0x0086] = (3056 & 0xff) as u8;
    assert_eq!(
        runner42.update_from_ram(&ram42, 102).outcome,
        Some(ClockDuckOutcome::Fell)
    );

    // 4-2 Cloud Warp Zone (`0x2F`) platform at x>=768 fails cleanly.
    let mut ram_cloud = make_ram(3, 1, 0x2f, 64);
    let mut cloud = SmbAdapter::new(NesSmbCoursePattern::SmbMidGame);
    cloud.reset_from_ram(&ram_cloud);
    ram_cloud[0x006d] = (768 >> 8) as u8;
    ram_cloud[0x0086] = (768 & 0xff) as u8;
    assert_eq!(
        cloud.update_from_ram(&ram_cloud, 50).outcome,
        Some(ClockDuckOutcome::Fell)
    );
}

#[test]
fn smb_exit_pipe_sensing_keeps_solid_collision_and_directs_goal_to_mouth() {
    use super::polar::NES_SENSOR_RANGE_PX;

    let set_tile = |ram: &mut [u8; 0x800], col: usize, row: usize, tile: u8| {
        let page = (col / 16) & 1;
        let c = col % 16;
        ram[0x0500 + page * (16 * 13) + row * 16 + c] = tile;
    };

    // Build authentic 1-2 exit pipe geometry at cam_x = 2496 (left_col = 156):
    // raised brick floor at r08..r10 (`cols 160..171`), horizontal pipe `1C 1D 1E` at r06
    // and `1F 20 21` at r07 (`cols 166..168`), vertical shaft `14 15` at `cols 168..169`.
    let mut ram = [0_u8; 0x800];
    ram[0x000e] = 0x08;
    ram[0x00b5] = 1;
    ram[0x071a] = (2496 >> 8) as u8;
    ram[0x071c] = (2496 & 0xff) as u8;
    ram[0x074e] = 2; // underground
    ram[0x074f] = 0; // 0x40
    ram[0x0770] = 1;
    ram[0x0772] = 3;
    for col in 160..172 {
        for row in 8..13 {
            set_tile(&mut ram, col, row, 0x52);
        }
    }
    for row in 0..8 {
        set_tile(&mut ram, 168, row, 0x14);
        set_tile(&mut ram, 169, row, 0x15);
    }
    set_tile(&mut ram, 166, 6, 0x1c);
    set_tile(&mut ram, 167, 6, 0x1d);
    set_tile(&mut ram, 168, 6, 0x1e);
    set_tile(&mut ram, 166, 7, 0x1f);
    set_tile(&mut ram, 167, 7, 0x20);
    set_tile(&mut ram, 168, 7, 0x21);

    let adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_2);
    let mut obs_floor = CreatureObservation::default();
    // 1. Small Mario approaching on raised brick floor r08 (`y=128`, center world_y=88) at x=2608.
    ram[0x006d] = (2608 >> 8) as u8;
    ram[0x0086] = (2608 & 0xff) as u8;
    ram[0x00ce] = 128;
    adapter
        .encode_ram_into(&ram, 10, CreatureControls::default(), &mut obs_floor)
        .unwrap();

    // `0x1F` at col 166 (`x=2656..2672`, center 2664, world_y=88) must emit `ClockExit`
    // and set `goal` right at `(2664 - 2616, 88 - 88) = (+48, 0)` (not the +192 fallback).
    let expected_floor_dx = 48.0 / NES_SENSOR_RANGE_PX;
    assert!(
        (obs_floor.self_goal[0] - expected_floor_dx).abs() < 1e-4
            && obs_floor.self_goal[1].abs() < 1e-4,
        "floor approach goal should point straight to 0x1F mouth (+48, 0), got ({}, {})",
        obs_floor.self_goal[0] * NES_SENSOR_RANGE_PX,
        obs_floor.self_goal[1] * NES_SENSOR_RANGE_PX
    );
    assert!(
        obs_floor
            .objects
            .iter()
            .any(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5),
        "0x1F exit pipe must emit ObjectKind::ClockExit"
    );
    // And `0x1F` must remain SOLID to forward rays (ray 0 points right at +0° -> hits x=2656, dist=40 px).
    assert!(
        obs_floor.geometry.rays[0][0] > 0.5
            && (obs_floor.geometry.rays[0][1] * NES_SENSOR_RANGE_PX - 40.0).abs() < 2.0,
        "0x1F exit pipe must remain solid in polar rays, got hit={} dist={} px",
        obs_floor.geometry.rays[0][0],
        obs_floor.geometry.rays[0][1] * NES_SENSOR_RANGE_PX
    );

    // 2. Small Mario jumping ON TOP of the horizontal pipe against the shaft (`x=2674, y=96` -> world_y=120):
    // `goal` must point BACK-LEFT (`-18 px`) and DOWN (`-32 px`) toward the floor mouth!
    ram[0x006d] = (2674 >> 8) as u8;
    ram[0x0086] = (2674 & 0xff) as u8;
    ram[0x00ce] = 96;
    let mut obs_top = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 11, CreatureControls::default(), &mut obs_top)
        .unwrap();
    assert!(
        (obs_top.self_goal[0] * NES_SENSOR_RANGE_PX - (-18.0)).abs() < 0.5
            && (obs_top.self_goal[1] * NES_SENSOR_RANGE_PX - (-32.0)).abs() < 0.5,
        "pipe-top goal must point back-left and down (-18, -32) to 0x1F mouth, got ({}, {})",
        obs_top.self_goal[0] * NES_SENSOR_RANGE_PX,
        obs_top.self_goal[1] * NES_SENSOR_RANGE_PX
    );

    // 3. Underwater `0x6C` exit pipe at r06 col 168 pulls Mario UP-and-RIGHT from the ocean floor.
    let mut water_ram = [0_u8; 0x800];
    water_ram[0x000e] = 0x08;
    water_ram[0x00b5] = 1;
    water_ram[0x0704] = 1; // underwater
    water_ram[0x071a] = (2816 >> 8) as u8;
    water_ram[0x071c] = 0;
    water_ram[0x0770] = 1;
    water_ram[0x0772] = 3;
    set_tile(&mut water_ram, 189, 5, 0x6b);
    set_tile(&mut water_ram, 189, 6, 0x6c);
    set_tile(&mut water_ram, 188, 7, 0x69);
    set_tile(&mut water_ram, 189, 7, 0x69);
    // Mario swimming near the ocean floor at x=2960, y=176 (center world_y=40) vs 0x6C at (3032, 104).
    water_ram[0x006d] = (2960 >> 8) as u8;
    water_ram[0x0086] = (2960 & 0xff) as u8;
    water_ram[0x00ce] = 176;
    let mut obs_water = CreatureObservation::default();
    adapter
        .encode_ram_into(&water_ram, 12, CreatureControls::default(), &mut obs_water)
        .unwrap();
    assert!(
        (obs_water.self_goal[0] * NES_SENSOR_RANGE_PX - 64.0).abs() < 0.5
            && (obs_water.self_goal[1] * NES_SENSOR_RANGE_PX - 64.0).abs() < 0.5,
        "underwater 0x6C goal should point up-right (+64, +64), got ({}, {})",
        obs_water.self_goal[0] * NES_SENSOR_RANGE_PX,
        obs_water.self_goal[1] * NES_SENSOR_RANGE_PX
    );

    // 4. Flagpole (`0x24`) takes priority over `ExitPipe` if both are ever visible.
    set_tile(&mut ram, 171, 0, 0x24);
    let mut obs_flag = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 13, CreatureControls::default(), &mut obs_flag)
        .unwrap();
    assert!(
        obs_flag.self_goal[1] > 0.0,
        "flagpole orb at r00 (world_y=200) must take priority over lower 0x1F exit pipe"
    );
}

#[test]
fn smb_exit_pipe_scoring_blocks_stall_extension_and_credits_all_overworld_exit_rooms() {
    let make_ram = |world: u8, level: u8, area_id: u8, x: u16| {
        let mut ram = [0_u8; 0x800];
        ram[0x000e] = 0x08;
        ram[0x00b5] = 1;
        ram[0x074e] = (area_id >> 5) & 0x03;
        ram[0x074f] = area_id & 0x1f;
        ram[0x075a] = 2;
        ram[0x075f] = world;
        ram[0x075c] = level;
        ram[0x0760] = 2;
        ram[0x0770] = 1;
        ram[0x0772] = 3;
        ram[0x006d] = (x >> 8) as u8;
        ram[0x0086] = (x & 0xff) as u8;
        ram
    };
    let set_x = |ram: &mut [u8; 0x800], x: u16| {
        ram[0x006d] = (x >> 8) as u8;
        ram[0x0086] = (x & 0xff) as u8;
    };
    let set_area = |ram: &mut [u8; 0x800], area_id: u8| {
        ram[0x074e] = (area_id >> 5) & 0x03;
        ram[0x074f] = area_id & 0x1f;
    };

    // 1. In 1-2 (`0x40`), creeping on top of the pipe (`2640 -> 2674`) must NOT reset
    // the 300-tick stall timer (`area_stall_anchor_x` is clamped at `max_valid_x = 2640`).
    let mut ram = make_ram(0, 1, 0x40, 40);
    let mut adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_2);
    adapter.reset_from_ram(&ram);
    set_x(&mut ram, 2640);
    assert_eq!(adapter.update_from_ram(&ram, 100).outcome, None);
    let mut stalled_tick = None;
    for step in 1..=305_u64 {
        // Slowly creep +1 px every 8 frames across pipe top (2641..2674).
        let top_x = (2640 + (step / 8) as u16).min(2674);
        set_x(&mut ram, top_x);
        if adapter.update_from_ram(&ram, 100 + step).outcome == Some(ClockDuckOutcome::TimedOut) {
            stalled_tick = Some(step);
            break;
        }
    }
    assert_eq!(
        stalled_tick,
        Some(NesSmbCoursePattern::Smb1_2.stall_ticks()),
        "creeping on top of 1-2 exit pipe past x=2640 must not extend stall timeout"
    );

    // 2. Both 4-2 (`0x41`, mouth clamp 2976) and 2-2 (`0x01`, mouth clamp 3008) spawn in overworld
    // exit room `0x25` at `x=2872` (behind mouth X!). Realistic multi-frame transition
    // (`sub=0x02 -> task=1 x=0 -> sub=0x07 x=2872 -> sub=0x08 x=2872`) must still strictly
    // outscore the pre-pipe position and climb monotonically to flagpole at x=3161.
    for (label, pattern, world, level, src_area, mouth_x, over_x) in [
        (
            "4-2",
            NesSmbCoursePattern::SmbMidGame,
            3,
            1,
            0x41_u8,
            2976_u16,
            3010_u16,
        ),
        (
            "2-2",
            NesSmbCoursePattern::SmbWater,
            1,
            1,
            0x01_u8,
            3008_u16,
            3026_u16,
        ),
    ] {
        let mut r = make_ram(world, level, src_area, 40);
        let mut a = SmbAdapter::new(pattern);
        a.reset_from_ram(&r);
        set_x(&mut r, mouth_x);
        let p_mouth = a.update_from_ram(&r, 100);
        set_x(&mut r, over_x);
        let p_over = a.update_from_ram(&r, 101);
        assert_eq!(
            (
                p_over.crossings,
                p_over.crossing_cleared,
                p_over.crossing_milli
            ),
            (
                p_mouth.crossings,
                p_mouth.crossing_cleared,
                p_mouth.crossing_milli
            ),
            "{label}: jumping/swimming past exit pipe ({over_x}) must not beat mouth ({mouth_x})"
        );

        // Pipe slide (`sub=0x02`) -> area load (`0x25`, `task=1`, `x=0`) -> pipe rise (`sub=0x07`, `x=2872`) -> active (`sub=0x08`, `x=2872`).
        r[0x000e] = 0x02;
        assert_eq!(a.update_from_ram(&r, 110).outcome, None);
        set_area(&mut r, 0x25);
        r[0x000e] = 0x00;
        r[0x0772] = 1;
        set_x(&mut r, 0);
        let p_loading = a.update_from_ram(&r, 120);
        assert_eq!(p_loading.outcome, None);
        r[0x000e] = 0x07;
        r[0x0772] = 3;
        set_x(&mut r, 2872);
        assert_eq!(a.update_from_ram(&r, 130).outcome, None);
        r[0x000e] = 0x08;
        let p_emerge = a.update_from_ram(&r, 140);
        assert!(
            (
                p_emerge.crossings,
                p_emerge.crossing_cleared,
                p_emerge.crossing_milli
            ) > (
                p_mouth.crossings,
                p_mouth.crossing_cleared,
                p_mouth.crossing_milli
            ),
            "{label}: emerging in 0x25 at x=2872 must strictly outscore mouth ({mouth_x})"
        );
        // Must NOT add bogus 2872 px from loading-frame x=0!
        assert!(
            p_emerge.crossings <= p_mouth.crossings + 1,
            "{label}: exit-room spawn must not count loading x=0..2872 as distance (got {} vs {})",
            p_emerge.crossings,
            p_mouth.crossings
        );
        set_x(&mut r, 3000);
        let p_walk = a.update_from_ram(&r, 180);
        assert!(
            (
                p_walk.crossings,
                p_walk.crossing_cleared,
                p_walk.crossing_milli
            ) > (
                p_emerge.crossings,
                p_emerge.crossing_cleared,
                p_emerge.crossing_milli
            ),
            "{label}: walking from 2872 -> 3000 in 0x25 must increase progress monotonically"
        );
        set_x(&mut r, 3161);
        r[0x000e] = 0x04;
        assert_eq!(
            a.update_from_ram(&r, 220).outcome,
            Some(ClockDuckOutcome::Exited)
        );
    }

    // 3. Bonus room exits (`0x42 -> 0x25` in 1-1 and `0x42 -> 0x40` in 1-2) must NOT
    // receive exit-room bonus credit.
    let mut b11 = make_ram(0, 0, 0x25, 40);
    b11[0x0760] = 0;
    let mut a11 = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
    a11.reset_from_ram(&b11);
    set_x(&mut b11, 920);
    let _ = a11.update_from_ram(&b11, 50);
    set_area(&mut b11, 0x42);
    set_x(&mut b11, 24);
    let _ = a11.update_from_ram(&b11, 60);
    set_area(&mut b11, 0x25);
    set_x(&mut b11, 2616);
    let p_ret = a11.update_from_ram(&b11, 100);
    // Exact real distance `2616 - 40 = 2576` -> 5 crossings (`5 * 512 = 2560`), `crossing_cleared = 0`.
    assert_eq!((p_ret.crossings, p_ret.crossing_cleared), (5, 0));

    // 4. SmbWorld1 gauntlet (`1-1 -> 1-2` via `0x40 -> 0x25` -> `1-3`) must keep level
    // floor aligned to `levels_cleared * 3200` without double-adding `stage_offset_px`.
    let mut w1 = make_ram(0, 0, 0x25, 40);
    w1[0x0760] = 0;
    let mut aw1 = SmbAdapter::new(NesSmbCoursePattern::SmbWorld1);
    aw1.reset_from_ram(&w1);
    set_x(&mut w1, 3160);
    let _ = aw1.update_from_ram(&w1, 100);
    w1[0x000e] = 0x04;
    assert_eq!(aw1.update_from_ram(&w1, 110).outcome, None);
    // Advance to 1-2 underground (`0x40`).
    w1[0x075c] = 1;
    w1[0x0760] = 2;
    set_area(&mut w1, 0x40);
    w1[0x000e] = 0x08;
    set_x(&mut w1, 40);
    assert_eq!(aw1.update_from_ram(&w1, 150).crossings, 6);
    // Walk to 1-2 exit pipe -> enter 0x25 -> flagpole -> advance to 1-3 (`0x26`).
    set_x(&mut w1, 2642);
    let _ = aw1.update_from_ram(&w1, 200);
    set_area(&mut w1, 0x25);
    set_x(&mut w1, 2872);
    let _ = aw1.update_from_ram(&w1, 220);
    set_x(&mut w1, 3161);
    w1[0x000e] = 0x04;
    assert_eq!(aw1.update_from_ram(&w1, 250).outcome, None);
    w1[0x075c] = 2;
    w1[0x0760] = 3;
    set_area(&mut w1, 0x26);
    w1[0x000e] = 0x08;
    set_x(&mut w1, 40);
    let p_1_3 = aw1.update_from_ram(&w1, 280);
    assert_eq!(
        p_1_3.crossings, 12,
        "1-3 start after 1-2 exit-room transition should sit at 2*3200=6400 (12 crossings), not 17+"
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
    let mut solid_rows = [0_u64; MAX_TILE_GRID_ROWS];
    let mut boxes = Vec::new();
    for (r, row_bits) in solid_rows.iter_mut().take(13).enumerate() {
        for c in 0..32 {
            let is_solid = (r <= 1 && !(10..=11).contains(&c)) // ground with 2-tile pit
                || ((2..=4).contains(&r) && (14..=15).contains(&c)) // 3-tile tall pipe
                || (r == 5 && (6..=9).contains(&c)); // floating brick platform
            if is_solid {
                *row_bits |= 1_u64 << c;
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
        sensor_range: super::polar::NES_SENSOR_RANGE_PX,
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

    // Build two distinct valid NROM cartridges: synthetic 32K SMB1 (authentic CHR "NINTENDO"
    // + PRG "MARIO"/"WORLD" signatures) vs 16K non-SMB.
    let mut smb_builder = NromBuilder::new_32k();
    smb_builder.write_chr(0x1fab, &[0x17, 0x12, 0x17, 0x1d, 0x0e, 0x17, 0x0d, 0x18]);
    smb_builder.write(0x8755, &[0x16, 0x0a, 0x1b, 0x12, 0x18]); // "MARIO"
    smb_builder.write(0x875d, &[0x20, 0x18, 0x1b, 0x15, 0x0d]); // "WORLD"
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
    let mut solid_rows = [0_u64; MAX_TILE_GRID_ROWS];
    let mut boxes = Vec::new();
    for (r, row_bits) in solid_rows.iter_mut().take(4).enumerate() {
        for c in 0..8 {
            if r == 0 || c == 4 {
                *row_bits |= 1_u64 << c;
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
        sensor_range: super::polar::NES_SENSOR_RANGE_PX,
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
    let mut solid_rows = [0_u64; MAX_TILE_GRID_ROWS];
    let mut all_boxes = Vec::new();
    for c in 0..8 {
        if c == 3 || c == 4 {
            continue; // pit under the moving lift
        }
        solid_rows[0] |= 1_u64 << c;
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
        sensor_range: super::polar::NES_SENSOR_RANGE_PX,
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
    let nearest_dist_px = obs.geometry.nearest[1] * super::polar::NES_SENSOR_RANGE_PX;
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

    // 7. Grounded Bowser (`$078A > 1`) ignores stale `$00A0` left over from a prior
    // `$15` flame (`0x0B` -> `-660 px/s`), reports `vx = 0` when pinned (`$078A != 0`,
    // `x_lo >= 0xC8`, and Mario strictly to Bowser's right), resumes walking when Mario
    // is at equal/less X even with stale east facing (`$0046 == 1`), and reports live
    // fixed-point `vy` at takeoff (`$078A == 1`) and mid-jump (`$078A == 0`).
    let mut ram = base_ram();
    ram[0x000f] = 1;
    ram[0x0016] = 0x2d;
    ram[0x0087] = 160;
    ram[0x00b6] = 1;
    ram[0x00cf] = 128;
    ram[0x00a0] = 0x0b; // stale flame byte
    ram[0x0434] = 0x40;
    ram[0x078a] = 0x21; // grounded walk countdown
    ram[0x0365] = 0x02; // walking east +30 px/s
    let (bvx, bvy) = find_only_hazard_vel(&ram);
    assert!(
        (bvx - 30.0).abs() < 1e-3 && bvy.abs() < 1e-3,
        "grounded Bowser must ignore stale $00A0: ({bvx}, {bvy})"
    );
    ram[0x0046] = 1; // east facing
    ram[0x0087] = 0xc8; // Bowser x = 0xC8
    ram[0x0086] = 0xc9; // Mario strictly to Bowser's right -> pinned
    let (bvx_pin, bvy_pin) = find_only_hazard_vel(&ram);
    assert!(
        bvx_pin.abs() < 1e-3 && bvy_pin.abs() < 1e-3,
        "pinned Bowser (Mario > Bowser X) must report vx=0: ({bvx_pin}, {bvy_pin})"
    );
    ram[0x0086] = 0xc8; // equal X with stale east facing -> walks again (+30 px/s)
    let (bvx_eq, bvy_eq) = find_only_hazard_vel(&ram);
    assert!(
        (bvx_eq - 30.0).abs() < 1e-3 && bvy_eq.abs() < 1e-3,
        "Bowser at equal X with stale facing=1 must resume walking: ({bvx_eq}, {bvy_eq})"
    );
    ram[0x078a] = 1; // takeoff boundary (`$FE:00` -> +120 px/s Y-up)
    ram[0x00a0] = 0xfe;
    ram[0x0434] = 0x00;
    let (_, bvy_takeoff) = find_only_hazard_vel(&ram);
    assert!(
        (bvy_takeoff - 120.0).abs() < 1e-2,
        "Bowser timer-1 takeoff vy: {bvy_takeoff}"
    );
    ram[0x078a] = 0; // airborne fall() active
    ram[0x0434] = 0x40; // -2 + 0.25 = -1.75 px/frame -> +105 px/s Y-up
    let (_, bvy_air) = find_only_hazard_vel(&ram);
    assert!(
        (bvy_air - 105.0).abs() < 1e-2,
        "airborne Bowser fixed-point vy: {bvy_air}"
    );

    // 8. Arcing/falling enemies (`$0E` hopper, `$14` flying Cheep-Cheep) and falling
    // walkers/shells (`0x01`, `0x02`, `0xC4`) include `$0434/256` sub-pixel `vy`, while
    // grounded walkers/shells (`0x00`, `0x04`, `0x84`) ignore stale `$0434`.
    let mut ram = base_ram();
    ram[0x000f] = 1;
    ram[0x0016] = 0x0e;
    ram[0x0087] = 150;
    ram[0x00b6] = 1;
    ram[0x00cf] = 160;
    ram[0x0058] = 0xf8; // -30 px/s
    ram[0x00a0] = 0x00;
    ram[0x0434] = 0xc0; // +0.75 px/frame down -> -45 px/s Y-up
    let (hvx, hvy) = find_only_hazard_vel(&ram);
    assert!(
        (hvx - (-30.0)).abs() < 1e-3 && (hvy - (-45.0)).abs() < 1e-2,
        "hopper sub-pixel vy: ({hvx}, {hvy})"
    );
    ram[0x0016] = 0x14; // flying Cheep-Cheep arcing upward
    ram[0x0058] = 0x10; // +60 px/s
    ram[0x00a0] = 0xff; // -1 + 0.5 = -0.5 px/frame -> +30 px/s Y-up
    ram[0x0434] = 0x80;
    let (cvx, cvy) = find_only_hazard_vel(&ram);
    assert!(
        (cvx - 60.0).abs() < 1e-3 && (cvy - 30.0).abs() < 1e-2,
        "flying Cheep-Cheep fixed-point vel: ({cvx}, {cvy})"
    );
    ram[0x00a0] = 0x00;
    ram[0x0434] = 0xc0; // +0.75 px/frame down -> -45 px/s Y-up
    for (enemy_id, state, expected_vy, label) in [
        (0x06_u8, 0x00_u8, 0.0_f32, "grounded Goomba"),
        (0x06, 0x01, -45.0, "falling Goomba"),
        (0x00, 0x84, 0.0, "grounded kicked Koopa shell"),
        (0x00, 0xc4, -45.0, "falling kicked Koopa shell"),
        (0x02, 0x04, 0.0, "grounded stationary Buzzy shell"),
        (0x02, 0x02, -45.0, "falling stationary Buzzy shell"),
    ] {
        ram[0x0016] = enemy_id;
        ram[0x001e] = state;
        let (_, vy) = find_only_hazard_vel(&ram);
        assert!(
            (vy - expected_vy).abs() < 1e-2,
            "{label} (id={enemy_id:#04x}, state={state:#04x}): expected vy={expected_vy}, got {vy}"
        );
    }

    // 9. Horizontal hovering Green Paratroopa (`$10`) includes ±15 px/s vertical sway from `$0009 & 0x40`.
    let mut ram = base_ram();
    ram[0x000f] = 1;
    ram[0x0016] = 0x10;
    ram[0x0087] = 150;
    ram[0x00b6] = 1;
    ram[0x00cf] = 120;
    ram[0x0058] = 0x10;
    ram[0x00a0] = 0x02; // east
    ram[0x0009] = 0x00; // bit 6 clear -> rising +15 px/s
    let (pvx, pvy_up) = find_only_hazard_vel(&ram);
    assert!(
        (pvx - 60.0).abs() < 1e-3 && (pvy_up - 15.0).abs() < 1e-3,
        "Paratroopa $10 rising: ({pvx}, {pvy_up})"
    );
    ram[0x0009] = 0x40; // bit 6 set -> sinking -15 px/s
    let (_, pvy_dn) = find_only_hazard_vel(&ram);
    assert!(
        (pvy_dn - (-15.0)).abs() < 1e-3,
        "Paratroopa $10 sinking: {pvy_dn}"
    );

    // 10. Drop-lift (`$29`) in slot 2 reports `nearest[5] == 0` when un-ridden (`$03A4 = 0xFF`)
    // despite stale `$00A2 = 0x01, $0436 = 0x40` (-75 px/s), and reports `-75 px/s` when
    // ridden (`$03A4 = 0x02`, matching ROM `$DBEA–$DBED` storing the slot index).
    let mut ram = base_ram();
    ram[0x0086] = 64; // Mario x = 64 (center 72)
    ram[0x00ce] = 160; // Small Mario center screen_y = 184 (world_y = 56), feet at 192
    ram[0x000f + 2] = 1;
    ram[0x0016 + 2] = 0x29;
    ram[0x0087 + 2] = 48; // 48 px wide lift covering x = 48..96 directly beneath Mario
    ram[0x00b6 + 2] = 1;
    ram[0x00cf + 2] = 192;
    ram[0x00a0 + 2] = 0x01; // +1.25 px/frame down -> -75 px/s Y-up
    ram[0x0434 + 2] = 0x40;
    ram[0x03a2 + 2] = 0xff; // un-ridden
    adapter
        .encode_ram_into(&ram, 30, CreatureControls::default(), &mut obs)
        .unwrap();
    let un_ridden_vy = obs.geometry.nearest[5] * speed_norm;
    assert!(
        un_ridden_vy.abs() < 1e-2,
        "un-ridden drop-lift must report nearest vy=0, got {un_ridden_vy}"
    );
    ram[0x03a2 + 2] = 0x02; // ridden by slot 2
    adapter
        .encode_ram_into(&ram, 31, CreatureControls::default(), &mut obs)
        .unwrap();
    let ridden_vy = obs.geometry.nearest[5] * speed_norm;
    assert!(
        (ridden_vy - (-75.0)).abs() < 1e-2,
        "ridden slot-2 drop-lift must report nearest vy=-75 px/s, got {ridden_vy}"
    );
}

#[test]
fn smb_world_snapshot_matches_ram_encoder_bit_for_bit() {
    use super::polar::SolidBox;
    use super::smb::{
        SmbHazardSnapshot, SmbPlayerForm, SmbPlayerSnapshot, SmbPowerupSnapshot, SmbWorldSnapshot,
        encode_world_snapshot_into, screen_to_world_y,
    };
    use engine_core::Vec2;

    let mut ram = [0_u8; 0x0800];
    // Mid-scroll camera (`cam_x = 0x0108`, left col = 16, grid_origin = 256, visible_cols = 17).
    ram[0x071a] = 1;
    ram[0x071c] = 8;
    ram[0x0725] = 3; // loader head well ahead
    ram[0x0726] = 0;
    // Big Mario at world X = 320 (local x = 64 -> center 72), top screen_y = 144 (center 160 -> world_y 80).
    ram[0x0756] = 1; // Big Mario
    ram[0x006d] = 1;
    ram[0x0086] = 64;
    ram[0x00b5] = 1;
    ram[0x00ce] = 144;
    ram[0x0057] = 0x10; // +60 px/s
    ram[0x009f] = 0xff; // -1 px/f -> +60 px/s Y-up
    ram[0x001d] = 1; // airborne
    // HUD clock: 350 -> 140.0 s.
    ram[0x07f8] = 3;
    ram[0x07f9] = 5;
    ram[0x07fa] = 0;

    // Populate visible tiles in the ring buffer (`col = 16..33` -> page 1 cols 0..15, page 0 col 0).
    let set_buf = |ram: &mut [u8], col: usize, row: usize, tile: u8| {
        let page = (col >> 4) & 1;
        let idx = 0x0500 + page * 0x00d0 + row * 16 + (col & 15);
        ram[idx] = tile;
    };
    for dc in 0..17 {
        set_buf(&mut ram, 16 + dc, 11, 0x54); // solid ground
        set_buf(&mut ram, 16 + dc, 12, 0x54);
    }
    set_buf(&mut ram, 16 + 6, 9, 0x67); // spring top
    set_buf(&mut ram, 16 + 6, 10, 0x68); // spring bottom
    set_buf(&mut ram, 16 + 8, 7, 0xc2); // coin
    set_buf(&mut ram, 16 + 14, 6, 0x25); // flagpole shaft (row 6 -> world_y = 104)
    set_buf(&mut ram, 16 + 14, 2, 0x24); // flagpole orb

    // Slot 0: Goomba (`0x06`, box row 2: [2,20,14,32]) at world X = 384 (local 128), y = 176.
    ram[0x000f] = 1;
    ram[0x0016] = 0x06;
    ram[0x006e] = 1;
    ram[0x0087] = 128;
    ram[0x00b6] = 1;
    ram[0x00cf] = 176;
    ram[0x0058] = 0xf8; // -30 px/s
    ram[0x049a] = 2;

    // Slot 1: Patrol lift (`0x28`, box row 5: [0,0,32,13]) at world X = 416 (local 160), y = 128.
    ram[0x000f + 1] = 1;
    ram[0x0016 + 1] = 0x28;
    ram[0x006e + 1] = 1;
    ram[0x0087 + 1] = 160;
    ram[0x00b6 + 1] = 1;
    ram[0x00cf + 1] = 128;
    ram[0x0058 + 1] = 0x08; // +30 px/s east
    ram[0x00a0 + 1] = 0x02;
    ram[0x049a + 1] = 5;

    // Slot 2: Active compressing jumpspring (`0x32`) overlapping the static `$67` at dc=6 (must deduplicate).
    ram[0x000f + 2] = 1;
    ram[0x0016 + 2] = 0x32;
    ram[0x006e + 2] = 1;
    ram[0x0087 + 2] = 96; // dc=6 -> x_base=96 -> center 104
    ram[0x00b6 + 2] = 1;
    ram[0x00cf + 2] = 180;

    // Slot 5: Mushroom power-up (`0x2e`, box row 9: [3,14,13,20]) at world X = 352 (local 96), y = 128.
    ram[0x0014] = 1;
    ram[0x001b] = 0x2e;
    ram[0x0073] = 1;
    ram[0x008c] = 96;
    ram[0x00bb] = 1;
    ram[0x00d4] = 128;
    ram[0x005d] = 0x10; // +60 px/s
    ram[0x00a5] = 0x00;
    ram[0x049f] = 9;

    // Construct the exact same frame via the simulator-agnostic `SmbWorldSnapshot` API (no RAM).
    let mut manual = SmbWorldSnapshot::new(
        SmbPlayerSnapshot {
            position: Vec2::new(72.0, screen_to_world_y(160.0)),
            velocity: Vec2::new(60.0, 60.0),
            grounded: false,
            form: SmbPlayerForm::Big,
            underwater: false,
            remaining_seconds: 140.0,
        },
        17,
    );
    for dc in 0..17 {
        manual.set_metatile(11, dc, 0x54);
        manual.set_metatile(12, dc, 0x54);
    }
    manual.set_metatile(9, 6, 0x67);
    manual.set_metatile(10, 6, 0x68);
    manual.set_metatile(7, 8, 0xc2);
    manual.set_metatile(6, 14, 0x25);
    manual.set_metatile(2, 14, 0x24);
    manual.push_hazard(SmbHazardSnapshot {
        position: Vec2::new(128.0 + 8.0, screen_to_world_y(176.0 + 26.0)),
        velocity: Vec2::new(-30.0, 0.0),
        radius: 6.0,
        hazard_radius: 8.0,
    });
    manual.push_moving_solid(SolidBox {
        min_x: 160.0,
        max_x: 192.0,
        min_y: screen_to_world_y(128.0 + 13.0),
        max_y: screen_to_world_y(128.0),
        vx: 30.0,
        vy: 0.0,
    });
    manual.push_extra_spring(Vec2::new(104.0, screen_to_world_y(196.0)));
    manual.push_powerup(SmbPowerupSnapshot {
        position: Vec2::new(96.0 + 8.0, screen_to_world_y(128.0 + 17.0)),
        velocity: Vec2::new(60.0, 0.0),
        radius: 8.0,
    });

    let adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
    let extracted = adapter.extract_world_snapshot(&ram);
    assert_eq!(extracted, manual);

    let prev = CreatureControls {
        move_milli: 1000,
        jump: true,
        run: true,
        dive: false,
    };
    let mut obs_ram = CreatureObservation::default();
    let mut obs_snap = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 7, prev, &mut obs_ram)
        .unwrap();
    encode_world_snapshot_into(&manual, prev, &mut obs_snap).unwrap();

    // Bitwise (`f32::to_bits`) equality catches even `-0.0` vs `+0.0` sign drift.
    let to_bits = |slice: &[f32]| -> Vec<u32> { slice.iter().map(|v| v.to_bits()).collect() };
    assert_eq!(to_bits(&obs_ram.self_goal), to_bits(&obs_snap.self_goal));
    assert_eq!(
        obs_ram
            .geometry
            .cells
            .iter()
            .flatten()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>(),
        obs_snap
            .geometry
            .cells
            .iter()
            .flatten()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        to_bits(&obs_ram.geometry.hazard_cells),
        to_bits(&obs_snap.geometry.hazard_cells)
    );
    assert_eq!(
        obs_ram
            .geometry
            .rays
            .iter()
            .flatten()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>(),
        obs_snap
            .geometry
            .rays
            .iter()
            .flatten()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        to_bits(&obs_ram.geometry.nearest),
        to_bits(&obs_snap.geometry.nearest)
    );
    assert_eq!(
        obs_ram
            .objects
            .iter()
            .flatten()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>(),
        obs_snap
            .objects
            .iter()
            .flatten()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>()
    );

    // Independent semantic assertions (guarding against regressions shared by both paths):
    // Big Mario health = 0.85, height = 30/16, 1 ClockExit flagpole, 1 Goomba hazard,
    // 1 Mushroom power-up, 1 deduplicated spring landmark, and 1 coin.
    use engine_rapier::world::polar::policy::ObjectKind;
    assert!((obs_snap.self_goal[17] - 0.85).abs() < 1e-4);
    assert!((obs_snap.self_goal[21] - 30.0 / 16.0).abs() < 1e-4);
    let active_objs: Vec<_> = obs_snap.objects.iter().filter(|o| o[0] > 0.5).collect();
    assert_eq!(
        active_objs
            .iter()
            .filter(|o| o[ObjectKind::ClockExit as usize] > 0.5)
            .count(),
        1,
        "expected exactly 1 flagpole ClockExit object"
    );
    assert_eq!(
        active_objs
            .iter()
            .filter(|o| o[ObjectKind::OtherSolid as usize] > 0.5)
            .count(),
        1,
        "expected exactly 1 Goomba hazard object"
    );
    assert_eq!(
        active_objs
            .iter()
            .filter(|o| o[ObjectKind::Planet as usize] > 0.5)
            .count(),
        1,
        "expected exactly 1 mushroom power-up object"
    );
    assert_eq!(
        active_objs
            .iter()
            .filter(|o| o[ObjectKind::ClockEntrance as usize] > 0.5)
            .count(),
        2,
        "expected 1 deduplicated spring + 1 coin ClockEntrance objects"
    );
}

#[test]
fn smb_world_snapshot_handles_waypoints_underwater_and_bounds_without_nes_ram() {
    use super::smb::{
        SMB_BODY_LENGTH_PX, SMB_MAX_VISIBLE_COLS, SmbPlayerForm, SmbPlayerSnapshot,
        SmbWorldSnapshot, encode_world_snapshot_into,
    };
    use engine_core::Vec2;
    use engine_rapier::world::polar::policy::{ObjectKind, SPEED_SCALE};

    let base_player = SmbPlayerSnapshot {
        position: Vec2::new(64.0, 48.0),
        velocity: Vec2::ZERO,
        grounded: true,
        form: SmbPlayerForm::Small,
        underwater: false,
        remaining_seconds: 120.0,
    };

    // 1. Zero visible columns fails cleanly instead of panicking.
    let zero_snap = SmbWorldSnapshot::new(base_player, 0);
    let mut obs = CreatureObservation::default();
    assert!(encode_world_snapshot_into(&zero_snap, CreatureControls::default(), &mut obs).is_err());

    // 2. Oversized column counts clamp cleanly to SMB_MAX_VISIBLE_COLS.
    let over_snap = SmbWorldSnapshot::new(base_player, SMB_MAX_VISIBLE_COLS + 8);
    assert_eq!(over_snap.visible_cols, SMB_MAX_VISIBLE_COLS);
    assert!(encode_world_snapshot_into(&over_snap, CreatureControls::default(), &mut obs).is_ok());

    // 3. Off-screen waypoint hides distant vertical Y and suppresses metatile goals (`$25`).
    let mut wp_hi = SmbWorldSnapshot::new(base_player, 16);
    wp_hi.set_metatile(6, 12, 0x25); // flagpole must be overridden when waypoint is active
    wp_hi.waypoint = Some(Vec2::new(400.0, 190.0));
    let mut wp_lo = wp_hi.clone();
    wp_lo.waypoint = Some(Vec2::new(400.0, 20.0));
    let mut obs_hi = CreatureObservation::default();
    let mut obs_lo = CreatureObservation::default();
    encode_world_snapshot_into(&wp_hi, CreatureControls::default(), &mut obs_hi).unwrap();
    encode_world_snapshot_into(&wp_lo, CreatureControls::default(), &mut obs_lo).unwrap();
    assert_eq!(obs_hi.self_goal, obs_lo.self_goal);
    let exit_col = ObjectKind::ClockExit as usize;
    assert!(
        obs_hi
            .objects
            .iter()
            .all(|o| o[0] < 0.5 || o[exit_col] < 0.5),
        "off-screen waypoint must not emit a ClockExit object"
    );

    // 4. On-screen waypoint emits ClockExit and reflects exact vertical offset.
    let mut wp_vis = SmbWorldSnapshot::new(base_player, 16);
    wp_vis.waypoint = Some(Vec2::new(160.0, 144.0));
    let mut obs_vis = CreatureObservation::default();
    encode_world_snapshot_into(&wp_vis, CreatureControls::default(), &mut obs_vis).unwrap();
    assert!(
        obs_vis
            .objects
            .iter()
            .any(|o| o[0] > 0.5 && o[exit_col] > 0.5),
        "on-screen waypoint must emit ClockExit"
    );
    assert!(
        obs_vis.self_goal[1] > 0.1,
        "on-screen higher waypoint must expose +dy"
    );

    // 5. Underwater + Fire Mario physics scaling matches RAM path.
    let mut water_fire = SmbWorldSnapshot::new(
        SmbPlayerSnapshot {
            form: SmbPlayerForm::Fire,
            underwater: true,
            ..base_player
        },
        16,
    );
    water_fire.push_extra_spring(Vec2::new(120.0, 48.0));
    let mut obs_wf = CreatureObservation::default();
    encode_world_snapshot_into(&water_fire, CreatureControls::default(), &mut obs_wf).unwrap();
    let speed_norm = SPEED_SCALE * SMB_BODY_LENGTH_PX;
    assert!((obs_wf.self_goal[22] - 90.0 / speed_norm).abs() < 1e-4);
    assert!((obs_wf.self_goal[17] - 1.0).abs() < 1e-4); // Fire Mario health_fraction = 1.0
    assert!((obs_wf.self_goal[21] - 30.0 / SMB_BODY_LENGTH_PX).abs() < 1e-4); // Fire Mario height = 30 px

    // 6. Invalid moving solids (inverted min_y > max_y or NaN) return Err instead of panicking.
    use super::polar::SolidBox;
    let mut inverted_solid = SmbWorldSnapshot::new(base_player, 16);
    inverted_solid.push_moving_solid(SolidBox {
        min_x: 32.0,
        max_x: 64.0,
        min_y: 64.0,
        max_y: 48.0, // inverted!
        vx: 0.0,
        vy: 0.0,
    });
    assert!(
        encode_world_snapshot_into(&inverted_solid, CreatureControls::default(), &mut obs).is_err()
    );
    let mut nan_solid = SmbWorldSnapshot::new(base_player, 16);
    nan_solid.push_moving_solid(SolidBox {
        min_x: f32::NAN,
        max_x: 64.0,
        min_y: 32.0,
        max_y: 48.0,
        vx: 0.0,
        vy: 0.0,
    });
    assert!(encode_world_snapshot_into(&nan_solid, CreatureControls::default(), &mut obs).is_err());

    // 7. Five-slot dynamic `$32` spring candidates with an early duplicate still emit all 4
    // distinct springs (Codex B1 regression), while 5 distinct springs remain capped at 4.
    let mut ram = [0_u8; 0x0800];
    ram[0x00b5] = 1;
    ram[0x0086] = 64;
    ram[0x00ce] = 176;
    for (i, x) in [32_u8, 32, 64, 96, 128].into_iter().enumerate() {
        ram[0x000f + i] = 1;
        ram[0x0016 + i] = 0x32;
        ram[0x00b6 + i] = 1;
        ram[0x0087 + i] = x;
        ram[0x00cf + i] = 168;
    }
    let adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
    let mut obs_spr = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 0, CreatureControls::default(), &mut obs_spr)
        .unwrap();
    let entrance_col = ObjectKind::ClockEntrance as usize;
    let spring_count = obs_spr
        .objects
        .iter()
        .filter(|o| o[0] > 0.5 && o[entrance_col] > 0.5)
        .count();
    assert_eq!(
        spring_count, 4,
        "early duplicate $32 spring must not crowd out 4th distinct spring"
    );
    // All 5 distinct x positions still cap cleanly at SMB_MAX_SPRINGS = 4.
    ram[0x0087 + 1] = 160;
    adapter
        .encode_ram_into(&ram, 0, CreatureControls::default(), &mut obs_spr)
        .unwrap();
    let capped_count = obs_spr
        .objects
        .iter()
        .filter(|o| o[0] > 0.5 && o[entrance_col] > 0.5)
        .count();
    assert_eq!(capped_count, 4);

    // 8. Capacity-plus-one pushes saturate cleanly without panic or overflow.
    use super::smb::{
        SMB_MAX_EXTRA_SPRINGS, SMB_MAX_HAZARDS, SMB_MAX_MOVING_SOLIDS, SMB_MAX_POWERUPS,
        SmbHazardSnapshot, SmbPowerupSnapshot,
    };
    let mut cap_snap = SmbWorldSnapshot::new(base_player, 16);
    for _ in 0..=SMB_MAX_HAZARDS {
        cap_snap.push_hazard(SmbHazardSnapshot {
            position: Vec2::new(100.0, 48.0),
            velocity: Vec2::ZERO,
            radius: 6.0,
            hazard_radius: 8.0,
        });
    }
    for _ in 0..=SMB_MAX_MOVING_SOLIDS {
        cap_snap.push_moving_solid(SolidBox {
            min_x: 32.0,
            max_x: 64.0,
            min_y: 32.0,
            max_y: 44.0,
            vx: 0.0,
            vy: 0.0,
        });
    }
    for _ in 0..=SMB_MAX_POWERUPS {
        cap_snap.push_powerup(SmbPowerupSnapshot {
            position: Vec2::new(120.0, 48.0),
            velocity: Vec2::ZERO,
            radius: 8.0,
        });
    }
    for _ in 0..=SMB_MAX_EXTRA_SPRINGS {
        cap_snap.push_extra_spring(Vec2::new(80.0, 48.0));
    }
    assert_eq!(cap_snap.hazards().len(), SMB_MAX_HAZARDS);
    assert_eq!(cap_snap.moving_solids().len(), SMB_MAX_MOVING_SOLIDS);
    assert_eq!(cap_snap.powerups().len(), SMB_MAX_POWERUPS);
    assert_eq!(cap_snap.extra_springs().len(), SMB_MAX_EXTRA_SPRINGS);
    assert!(encode_world_snapshot_into(&cap_snap, CreatureControls::default(), &mut obs).is_ok());
}

#[test]
fn tile_grid_with_dynamic_boxes_matches_reference_on_shared_top_edge() {
    use super::polar::{
        MAX_TILE_GRID_ROWS, NesSelfState, SolidBox, TileGrid, encode_observation,
        encode_tile_grid_with_boxes_observation,
    };
    use engine_core::Vec2;

    // Exact shared-top-edge case: static tile [112,128]x[48,64] + moving lift [104,136]x[51,64].
    let mut solid_rows = [0_u64; MAX_TILE_GRID_ROWS];
    solid_rows[3] = 1_u64 << 7; // col 7 -> [112,128], row 3 -> [48,64]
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
        sensor_range: super::polar::NES_SENSOR_RANGE_PX,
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
fn smb_progress_percent_reflects_primary_slots_without_review_dilution() {
    use crate::remote::catalog::continuous_progress_percent_from_terms;

    // Tier 5 (SmbWater, multi-level, cases=6 -> 4 primary single-stage slots = 25 legs total):
    // Fitness terms score primary visits only, so 12.5 checkpoints = 50%.
    let t5_pct = continuous_progress_percent_from_terms(
        CreatureTask::NesSmb,
        6,
        Some(5),
        &[CoursePattern::NesSmb(NesSmbCoursePattern::SmbWater)],
        true,
        [0.0, 12.5, 0.0, 0.0, 0.0, 1500.0],
        0.95,
    );
    assert!(
        (t5_pct - 50.0).abs() < 0.1,
        "T5 primary batch (4 slots * 6.25 legs = 25) with 12.5 checkpoints should report 50%, got {t5_pct:.2}%"
    );

    // Tier 4 (SmbWorld1, single-stage, cases=6 -> capped 3 effective = 2 primary 4-level visits = 50 legs).
    let t4_pct = continuous_progress_percent_from_terms(
        CreatureTask::NesSmb,
        6,
        Some(4),
        &[CoursePattern::NesSmb(NesSmbCoursePattern::SmbWorld1)],
        true,
        [0.0, 25.0, 0.0, 0.0, 0.0, 3000.0],
        0.95,
    );
    assert!(
        (t4_pct - 50.0).abs() < 0.1,
        "T4 World 1 primary batch (2 slots * 25 legs = 50) with 25 checkpoints should report 50%, got {t4_pct:.2}%"
    );
}

#[test]
fn contra_controls_case_serde_and_gauntlet_sampling_cover_all_stages() {
    assert_eq!(
        ContraAdapter::controls_to_nes_buttons(ContraControls {
            move_x_milli: 0,
            aim_y_milli: 0,
            jump: false,
            fire: false,
        }),
        ControllerButtons::NONE
    );
    assert_eq!(
        ContraAdapter::controls_to_nes_buttons(ContraControls {
            move_x_milli: 800,
            aim_y_milli: 900,
            jump: true,
            fire: true,
        }),
        ControllerButtons::RIGHT
            | ControllerButtons::UP
            | ControllerButtons::A
            | ControllerButtons::B
    );
    assert_eq!(
        ContraAdapter::controls_to_nes_buttons(ContraControls {
            move_x_milli: -600,
            aim_y_milli: -700,
            jump: true,
            fire: false,
        }),
        ControllerButtons::LEFT | ControllerButtons::DOWN | ControllerButtons::A
    );

    // Every curriculum tier roundtrips through untagged CoursePattern serde.
    for (idx, pattern) in NesContraCoursePattern::ALL.into_iter().enumerate() {
        assert_eq!(pattern.tier() as usize, idx);
        assert_eq!(NesContraCoursePattern::from_tier(idx as u8), Some(pattern));
        let unified = CoursePattern::NesContra(pattern);
        let json = serde_json::to_string(&unified).unwrap();
        let parsed: CoursePattern = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, unified);
        assert_eq!(CoursePattern::parse_slug(pattern.slug()), Some(unified));
    }

    // ContraGauntlet samples all 7 starting stages (1..=7) across uncorrelated seeds.
    let mut seen_stages = [false; 8];
    for seed in 0..200_u64 {
        let stage = NesContraCoursePattern::ContraGauntlet.start_stage(seed);
        assert!((1..=7).contains(&stage));
        seen_stages[stage as usize] = true;
    }
    assert!(
        (1..=7).all(|s| seen_stages[s]),
        "ContraGauntlet must sample all starting stages 1..=7, got {seen_stages:?}"
    );

    let case = CreatureCase::NesContra(NesContraCase::seeded(
        17,
        NesContraCoursePattern::ContraStage3,
        true,
    ));
    let raw = serde_json::to_string(&case).unwrap();
    let decoded: CreatureCase = serde_json::from_str(&raw).unwrap();
    assert_eq!(decoded, case);
    assert_eq!(decoded.task(), CreatureTask::NesContra);
}

#[test]
fn contra_bg_collision_matches_scroll_and_nametable_wrap() {
    let mut ram = [0_u8; 2048];
    // Horizontal scroll = 200, vertical scroll = 0xE0 (standard horizontal level), PPUCTRL NT = 0.
    ram[0x00fc] = 0xe0;
    ram[0x00fd] = 200;
    ram[0x00ff] = 0x00;

    // For screen_y = 0x40 (64): 0x40 + 0xE0 = 0x120 (carry=1) -> +0x10 = 0x30 -> row_part = (0x30>>2)&0x3c = 0x0c.
    // For screen_x = 0x10 (16): 16 + 200 = 216 (no carry, NT 0) -> col_tile = 13 -> byte_off = 0x0c | 3 = 0x0f, sub_col = 1 -> bits 4..5.
    ram[0x0680 + 0x0f] = 0b00_01_00_00; // floor (1)
    assert_eq!(contra_bg_collision_code(&ram, 0x10, 0x40), 1);

    // For screen_x = 0x50 (80): 80 + 200 = 280 -> x_nt = 24 (carry=1 -> NT 1 -> +0x40), col_tile = 1 -> byte_off = 0x4c, sub_col = 1.
    ram[0x0680 + 0x4c] = 0b00_11_00_00; // solid (3)
    assert_eq!(contra_bg_collision_code(&ram, 0x50, 0x40), 3);

    // Water code (2) at screen_x = 0x00 (x_nt = 200, col_tile = 12, byte_off = 0x0f, sub_col = 0 -> bits 6..7).
    ram[0x0680 + 0x0f] |= 0b10_00_00_00;
    assert_eq!(contra_bg_collision_code(&ram, 0x00, 0x40), 2);

    // Below 0xE0 always returns empty (0).
    assert_eq!(contra_bg_collision_code(&ram, 0x00, 0xe0), 0);
}

#[test]
fn contra_observation_encodes_outdoor_vertical_and_indoor_entities_and_filters_spawners() {
    // 1. Outdoor Stage 1 (Jungle): floor, shootable soldier, enemy bullet, weapon falcon,
    //    Plated Door boss, player bullet, and Exploding Bridge spawner (must be filtered!).
    let mut ram = [0_u8; 2048];
    ram[0x0018] = 5; // GAME_ROUTINE_INDEX
    ram[0x002c] = 4; // LEVEL_ROUTINE_INDEX
    ram[0x0030] = 0; // Stage 1 Jungle
    ram[0x0040] = 0; // outdoor
    ram[0x0041] = 0; // horizontal
    ram[0x0058] = 0xff; // boss screen active
    ram[0x0090] = 1; // normal play
    ram[0x00aa] = 0x13; // Spread + Rapid
    ram[0x00c2] = 1; // aiming up-right
    ram[0x00fc] = 0xe0;
    ram[0x0334] = 96; // Bill X
    ram[0x031a] = 160; // Bill Y
    for b in &mut ram[0x0680..0x0700] {
        *b = 0b01_01_01_01;
    }
    // Slot 0: Soldier ($05)
    ram[0x04b8] = 1;
    ram[0x0528] = 0x05;
    ram[0x033e] = 160;
    ram[0x0324] = 160;
    ram[0x0598] = 0x00;
    // Slot 1: Bullet ($01)
    ram[0x04b8 + 1] = 1;
    ram[0x0528 + 1] = 0x01;
    ram[0x033e + 1] = 140;
    ram[0x0324 + 1] = 156;
    ram[0x0598 + 1] = 0x80;
    // Slot 2: Weapon Item ($00)
    ram[0x04b8 + 2] = 1;
    ram[0x0528 + 2] = 0x00;
    ram[0x033e + 2] = 120;
    ram[0x0324 + 2] = 120;
    // Slot 3: Plated Door Boss ($11)
    ram[0x04b8 + 3] = 1;
    ram[0x0528 + 3] = 0x11;
    ram[0x033e + 3] = 224;
    ram[0x0324 + 3] = 144;
    ram[0x0578 + 3] = 32;
    // Slot 4: Exploding Bridge ($12) — must be filtered out as non-entity spawner.
    ram[0x04b8 + 4] = 1;
    ram[0x0528 + 4] = 0x12;
    ram[0x033e + 4] = 110;
    ram[0x0324 + 4] = 176;
    // Player 1 active bullet
    ram[0x0388] = 4; // Spread bullet
    ram[0x03c8] = 128;
    ram[0x03b8] = 148;
    ram[0x0448] = 0; // P1 owner

    let adapter = ContraAdapter::new(NesContraCoursePattern::ContraStage1);
    let mut obs = CreatureObservation::default();
    adapter
        .encode_ram_into(
            &ram,
            60,
            ContraControls {
                move_x_milli: 1000,
                aim_y_milli: 500,
                jump: false,
                fire: true,
            },
            &mut obs,
        )
        .unwrap();

    // Check prev controls in self_goal[27..31] and contra_extras flags.
    assert!((obs.self_goal[27] - 1.0).abs() < 1e-4);
    assert!((obs.self_goal[28] - 0.5).abs() < 1e-4);
    assert_eq!(obs.self_goal[29], 0.0);
    assert_eq!(obs.self_goal[30], 1.0);
    assert!((obs.contra_extras[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
    assert!((obs.contra_extras[1] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4);
    assert_eq!(obs.contra_extras[6], 1.0); // weapon_spread
    assert_eq!(obs.contra_extras[7], 1.0); // rapid_fire
    assert_eq!(obs.contra_extras[11], 1.0); // boss_active

    let present: Vec<_> = obs.objects.iter().filter(|r| r[0] > 0.5).collect();
    assert_eq!(
        present.len(),
        5,
        "spawner $12 should be excluded; expected 5 objects"
    );
    assert!(
        present
            .iter()
            .any(|r| r[ObjectKind::OtherSolid as usize] > 0.5 && r[16] > 0.5 && r[17] > 0.5)
    );
    assert!(
        present
            .iter()
            .any(|r| r[ObjectKind::Sun as usize] > 0.5 && r[16] > 0.5)
    );
    assert!(
        present
            .iter()
            .any(|r| r[ObjectKind::Planet as usize] > 0.5 && r[16] < 0.5)
    );
    assert!(
        present
            .iter()
            .any(|r| r[ObjectKind::ClockExit as usize] > 0.5)
    );
    assert!(
        present
            .iter()
            .any(|r| r[ObjectKind::ClockEntrance as usize] > 0.5)
    );

    // 2. Indoor Base 1 cleared room exposes exit beacon and `is_indoor` / `indoor_cleared`.
    let mut indoor = [0_u8; 2048];
    indoor[0x0018] = 5;
    indoor[0x002c] = 4;
    indoor[0x0030] = 1; // Stage 2 Base 1
    indoor[0x0037] = 0x80; // INDOOR_SCREEN_CLEARED
    indoor[0x0040] = 1; // indoor
    indoor[0x0090] = 1;
    indoor[0x0334] = 128;
    indoor[0x031a] = 168;
    // Invisible indoor soldier generator ($19) must not appear.
    indoor[0x04b8] = 1;
    indoor[0x0528] = 0x19;
    let base_adapter = ContraAdapter::new(NesContraCoursePattern::ContraStage2);
    let mut obs_in = CreatureObservation::default();
    base_adapter
        .encode_ram_into(&indoor, 10, ContraControls::default(), &mut obs_in)
        .unwrap();
    assert_eq!(obs_in.contra_extras[8], 1.0); // is_indoor
    assert_eq!(obs_in.contra_extras[10], 1.0); // indoor_cleared
    let in_present: Vec<_> = obs_in.objects.iter().filter(|r| r[0] > 0.5).collect();
    assert_eq!(in_present.len(), 1);
    assert!(in_present[0][ObjectKind::ClockExit as usize] > 0.5);
}

#[test]
fn contra_progress_tracks_scroll_boss_hp_and_multi_stage_clears() {
    let mut ram = [0_u8; 2048];
    ram[0x0018] = 5;
    ram[0x002c] = 4;
    ram[0x0030] = 0; // Stage 1 Jungle
    ram[0x0032] = 2; // lives
    ram[0x0090] = 1; // active
    ram[0x0334] = 48;

    let mut adapter = ContraAdapter::new(NesContraCoursePattern::ContraStage1);
    adapter.reset_from_ram(&ram);

    // Advance 3 screens horizontally.
    ram[0x0064] = 3;
    ram[0x0065] = 64;
    let p1 = adapter.update_from_ram(&ram, 100);
    assert!(p1.outcome.is_none());
    assert!(p1.crossings >= 1);

    // Enter Defense Wall boss screen: damaging Plated Door ($11) adds monotonic progress
    // and resets the stall counter even while scrolling is locked.
    ram[0x0058] = 0xff;
    ram[0x04b8] = 1;
    ram[0x0528] = 0x11;
    ram[0x0578] = 32;
    let before_dmg = adapter.update_from_ram(&ram, 200);
    ram[0x0578] = 16; // half boss HP dealt
    let after_dmg = adapter.update_from_ram(&ram, 210);
    assert!(
        (after_dmg.crossings, after_dmg.crossing_milli)
            > (before_dmg.crossings, before_dmg.crossing_milli),
        "boss damage must advance progress during scroll-locked boss fight"
    );

    // Defeating the boss clears Stage 1 (`Exited`).
    ram[0x003b] = 1; // BOSS_DEFEATED_FLAG
    let cleared = adapter.update_from_ram(&ram, 220);
    assert_eq!(cleared.outcome, Some(ClockDuckOutcome::Exited));

    // Boss Eye (Stage 2) tracks real HP in `ENEMY_VAR_1` (`$05B8`).
    let mut ram2 = [0_u8; 2048];
    ram2[0x0018] = 5;
    ram2[0x002c] = 4;
    ram2[0x0030] = 1; // Base 1
    ram2[0x0032] = 2;
    ram2[0x0040] = 0x80; // indoor boss
    ram2[0x0090] = 1;
    ram2[0x04b8] = 1;
    ram2[0x0528] = 0x10; // Boss Eye
    ram2[0x0578] = 1;
    ram2[0x05b8] = 16; // real HP
    let mut b_adapter = ContraAdapter::new(NesContraCoursePattern::ContraStage2);
    b_adapter.reset_from_ram(&ram2);
    let b0 = b_adapter.update_from_ram(&ram2, 10);
    ram2[0x05b8] = 8; // 50% HP remaining
    let b1 = b_adapter.update_from_ram(&ram2, 20);
    assert!(b1.crossing_milli > b0.crossing_milli);

    // 1-life death terminates immediately as `Fell`.
    ram2[0x00b4] = 1; // PLAYER_DEATH_FLAG
    let dead = b_adapter.update_from_ram(&ram2, 25);
    assert_eq!(dead.outcome, Some(ClockDuckOutcome::Fell));
}

#[test]
fn contra_rom_detection_and_identity_verification_work() {
    use engine_nes::CartridgeImage;

    // Build a valid synthetic 128 KiB UxROM (Mapper 2, CHR-RAM) cartridge carrying
    // Contra's Level 1 header signature bytes.
    let mut bytes = vec![0_u8; 16 + 131_072];
    bytes[0..4].copy_from_slice(b"NES\x1a");
    bytes[4] = 8; // 8 * 16 KiB = 128 KiB PRG
    bytes[5] = 0; // CHR-RAM
    bytes[6] = 0x21; // Mapper 2, vertical mirroring
    bytes[16 + 0xb321..16 + 0xb329]
        .copy_from_slice(&[0x0b, 0x06, 0xf9, 0xff, 0x05, 0x08, 0x05, 0x08]);

    let img = Arc::new(CartridgeImage::parse(&bytes).unwrap());
    assert!(is_contra_cartridge(&img, None));

    // A generic UxROM cartridge without the Contra signature is rejected even if named `contra.nes`.
    let mut other = bytes.clone();
    other[16 + 0xb321..16 + 0xb329].fill(0);
    let other_img = CartridgeImage::parse(&other).unwrap();
    assert!(!is_contra_cartridge(&other_img, Some("megaman.nes")));
    assert!(!is_contra_cartridge(&other_img, Some("contra.nes")));

    let id = format_contra_rom_identity(img.identity());
    assert!(verify_contra_rom_identity(&img, &id).is_ok());
    assert!(verify_contra_rom_identity(&img, "131088:0000000000000000").is_err());

    let dir = tempfile::tempdir().unwrap();
    let other_named_contra = dir.path().join("fake_contra.nes");
    std::fs::write(&other_named_contra, &other).unwrap();
    assert!(
        contra::resolve_rom_for_run_in_dir(Some(&other_named_contra), None, None, None).is_err(),
        "blank Mapper 2 ROM must be rejected as an explicit Contra ROM"
    );

    // A Mapper 0 cartridge (bundled `falling.nes`) must also be rejected as an explicit Contra ROM.
    let falling_path = dir.path().join("falling.nes");
    std::fs::write(&falling_path, scenario_falling::FALLING_ROM).unwrap();
    assert!(
        contra::resolve_rom_for_run_in_dir(Some(&falling_path), None, None, None).is_err(),
        "Mapper 0 ROM must be rejected as an explicit Contra ROM"
    );

    std::fs::write(dir.path().join("contra.nes"), &bytes).unwrap();
    let found = discover_contra_rom_in_dir_matching(dir.path(), Some(&id)).unwrap();
    assert_eq!(format_contra_rom_identity(found.identity()), id);
}

#[test]
fn contra_gauntlet_waits_for_cleared_boss_flag_across_stage_transition() {
    let mut ram = [0_u8; 2048];
    ram[0x0018] = 5; // GAME_ROUTINE_INDEX
    ram[0x002c] = 4; // LEVEL_ROUTINE_INDEX
    ram[0x0030] = 0; // Stage 1
    ram[0x0032] = 2; // lives
    ram[0x0090] = 1; // active
    ram[0x0334] = 48;

    let mut adapter = ContraAdapter::new(NesContraCoursePattern::ContraGauntlet);
    adapter.reset_from_ram(&ram);

    // Advance and defeat Stage 1 boss at tick 3340 (`$003B = 01`).
    ram[0x0064] = 10;
    let _ = adapter.update_from_ram(&ram, 3300);
    ram[0x003b] = 0x01;
    let p_kill1 = adapter.update_from_ram(&ram, 3340);
    assert_eq!(p_kill1.outcome, None, "Gauntlet requires 2 stage clears");

    // Observed Stage 1 -> Stage 2 ROM transition: `$0030` increments while `$003B` is still `02`!
    ram[0x003b] = 0x02;
    let p_trans1 = adapter.update_from_ram(&ram, 3829);
    assert_eq!(p_trans1.outcome, None);

    ram[0x0030] = 1; // Stage 2 Base 1 begins while boss flag is still 0x02
    ram[0x0040] = 1;
    ram[0x0064] = 0;
    ram[0x002c] = 0; // loading
    let p_stale_flag = adapter.update_from_ram(&ram, 3830);
    assert_eq!(
        p_stale_flag.outcome, None,
        "stale `$003B == 02` across Stage 1->2 transition must NOT complete Gauntlet"
    );

    // Boss flag clears on tick 3836, gameplay becomes landed & active on tick 4074.
    ram[0x003b] = 0x00;
    let _ = adapter.update_from_ram(&ram, 3836);
    ram[0x002c] = 4;
    ram[0x0090] = 1;
    ram[0x031a] = 168; // landed in corridor
    let p_stage2_start = adapter.update_from_ram(&ram, 4074);
    assert_eq!(p_stage2_start.outcome, None);

    // Genuine Stage 2 boss defeat completes Gauntlet cleanly.
    ram[0x0040] = 0x80;
    ram[0x003b] = 0x01;
    let p_kill2 = adapter.update_from_ram(&ram, 5500);
    assert_eq!(p_kill2.outcome, Some(ClockDuckOutcome::Exited));
}

#[test]
fn contra_multi_stage_transition_from_long_stage5_to_stage6_never_falsely_stalls() {
    let mut ram = [0_u8; 2048];
    ram[0x0018] = 5;
    ram[0x002c] = 4;
    ram[0x0030] = 4; // Stage 5 Snow Field (long stage: 5,142+ px)
    ram[0x0032] = 2;
    ram[0x0090] = 1;
    ram[0x0334] = 48;

    let mut adapter = ContraAdapter::new(NesContraCoursePattern::ContraGauntlet);
    adapter.reset_from_ram(&ram);

    // Scroll 5,142 px through Stage 5 and clear Stage 5 boss.
    ram[0x0064] = 20;
    ram[0x0065] = 22;
    ram[0x0334] = 48;
    let p_s5_scroll = adapter.update_from_ram(&ram, 2000);
    assert!(p_s5_scroll.crossings >= 10);

    ram[0x0058] = 0xff;
    ram[0x003b] = 1;
    let p_s5_clear = adapter.update_from_ram(&ram, 2200);
    assert_eq!(p_s5_clear.outcome, None);

    // Transition to Stage 6 Energy Zone and land cleanly.
    ram[0x0030] = 5;
    ram[0x0058] = 0;
    ram[0x0064] = 0;
    ram[0x0065] = 0;
    ram[0x0334] = 48;
    ram[0x003b] = 0;
    let _ = adapter.update_from_ram(&ram, 2500);
    let p_s6_start = adapter.update_from_ram(&ram, 2510);
    assert_eq!(p_s6_start.outcome, None);
    let start_total = (p_s6_start.crossings, p_s6_start.crossing_milli);

    // Move steadily forward 480 px over 600 ticks (> default 360-tick stall window).
    let mut last = p_s6_start;
    for step in 1..=600_u64 {
        let px = (step * 480) / 600;
        let total_x = 48 + px;
        ram[0x0064] = (total_x / 256) as u8;
        ram[0x0065] = (total_x % 256) as u8;
        ram[0x0334] = 0;
        last = adapter.update_from_ram(&ram, 2510 + step);
        assert_eq!(
            last.outcome, None,
            "sustained movement on Stage 6 after long Stage 5 must not stall (step={step})"
        );
    }
    assert!(
        (last.crossings, last.crossing_milli) > start_total,
        "Stage 6 movement must continue advancing total progress smoothly"
    );
}

#[test]
fn contra_base1_boss_phases_and_stage4_replenishing_core_never_plateau_or_stall() {
    // 1. Base 1 Boss Room (`level = 1, loc = 0x80`): destroying all 4 Wall Plating pieces ($0A)
    //    must reserve Phase 2 budget for the Boss Eye ($10, ENEMY_VAR_1 = 16 -> 0), and each
    //    Boss Eye hit must advance progress and reset stall accounting.
    let mut ram = [0_u8; 2048];
    ram[0x0018] = 5;
    ram[0x002c] = 4;
    ram[0x0030] = 1; // Stage 2 Base 1
    ram[0x0032] = 2;
    ram[0x0040] = 0x80; // indoor boss room
    ram[0x0064] = 5;
    ram[0x0090] = 1;
    ram[0x0334] = 128;
    ram[0x031a] = 201;

    // 4 plating pieces (10 HP each) + Boss Eye slot waiting with VAR_1 = 0.
    for slot in 0..4 {
        ram[0x04b8 + slot] = 2;
        ram[0x0528 + slot] = 0x0a;
        ram[0x0578 + slot] = 10;
    }
    ram[0x04b8 + 4] = 1;
    ram[0x0528 + 4] = 0x10; // Boss Eye
    ram[0x0578 + 4] = 0xf0;
    ram[0x05b8 + 4] = 0; // VAR_1 still 0 before plating falls

    let mut adapter = ContraAdapter::new(NesContraCoursePattern::ContraStage2);
    adapter.reset_from_ram(&ram);
    let p_init = adapter.update_from_ram(&ram, 100);

    // Destroy all 4 wall plating pieces.
    for slot in 0..4 {
        ram[0x04b8 + slot] = 0;
        ram[0x0578 + slot] = 0;
    }
    ram[0x0087] = 4; // WALL_PLATING_DESTROYED
    let p_after_plating = adapter.update_from_ram(&ram, 400);
    assert!(
        (p_after_plating.crossings, p_after_plating.crossing_milli)
            > (p_init.crossings, p_init.crossing_milli),
        "destroying boss wall plating must earn Phase 1 progress"
    );

    // Boss Eye initializes with 16 HP at tick 1542; damage it down over >700 ticks (past 360-tick stall).
    ram[0x0578 + 4] = 1;
    ram[0x05b8 + 4] = 16;
    let p_eye_spawn = adapter.update_from_ram(&ram, 500);
    assert_eq!(p_eye_spawn.outcome, None);

    let mut tick = 500_u64;
    let mut prev_prog = (p_eye_spawn.crossings, p_eye_spawn.crossing_milli);
    for hp in (1..16).rev() {
        // Space hits by 60 ticks (1s each, 900 ticks total > 360-tick stall cutoff!).
        for _ in 0..59 {
            tick += 1;
            let mid = adapter.update_from_ram(&ram, tick);
            assert_eq!(mid.outcome, None, "active Boss Eye fight must not stall");
        }
        tick += 1;
        ram[0x05b8 + 4] = hp;
        let cur = adapter.update_from_ram(&ram, tick);
        assert_eq!(cur.outcome, None);
        let cur_prog = (cur.crossings, cur.crossing_milli);
        assert!(
            cur_prog > prev_prog,
            "Boss Eye HP drop to {hp} must strictly advance progress ({prev_prog:?} -> {cur_prog:?})"
        );
        prev_prog = cur_prog;
    }
    ram[0x05b8 + 4] = 0;
    ram[0x003b] = 1;
    let cleared = adapter.update_from_ram(&ram, tick + 10);
    assert_eq!(cleared.outcome, Some(ClockDuckOutcome::Exited));

    // 2. Stage 4 indoor corridor with a plated replenishing core: damaging through
    //    regeneration resets stall without stalling out.
    let mut ram4 = [0_u8; 2048];
    ram4[0x0018] = 5;
    ram4[0x002c] = 4;
    ram4[0x0030] = 3; // Stage 4 Base 2
    ram4[0x0032] = 2;
    ram4[0x0040] = 1; // indoor corridor
    ram4[0x0090] = 1;
    ram4[0x031a] = 168;
    ram4[0x04b8] = 2;
    ram4[0x0528] = 0x14; // Core
    ram4[0x0578] = 16;

    let mut a4 = ContraAdapter::new(NesContraCoursePattern::ContraStage4);
    a4.reset_from_ram(&ram4);
    let _ = a4.update_from_ram(&ram4, 1);

    // Damage core 16 -> 10, then core replenishes back to 16, then Bill shoots it down over 500 ticks.
    ram4[0x0578] = 10;
    let p_dmg1 = a4.update_from_ram(&ram4, 100);
    ram4[0x0578] = 16; // replenished
    let _ = a4.update_from_ram(&ram4, 200);
    let mut t4 = 200_u64;
    for hp in [14_u8, 12, 10, 8, 6, 4, 2, 0] {
        for _ in 0..80 {
            t4 += 1;
            let p = a4.update_from_ram(&ram4, t4);
            assert_eq!(
                p.outcome, None,
                "active damage on replenishing core must not stall at t={t4}"
            );
        }
        t4 += 1;
        ram4[0x0578] = hp;
        let p = a4.update_from_ram(&ram4, t4);
        assert_eq!(p.outcome, None);
    }
    ram4[0x0037] = 1; // INDOOR_SCREEN_CLEARED
    let p_clear_room = a4.update_from_ram(&ram4, t4 + 1);
    assert!(p_clear_room.crossing_milli > p_dmg1.crossing_milli);
}

#[test]
fn contra_indoor_boss_room_floor_and_indoor_jump_grounding() {
    // 1. Base 1 boss room (`loc = 0x80`, Bill standing at Y=201) must NOT place Bill inside the floor.
    let mut boss_ram = [0_u8; 2048];
    boss_ram[0x0018] = 5;
    boss_ram[0x002c] = 4;
    boss_ram[0x0030] = 1;
    boss_ram[0x0040] = 0x80;
    boss_ram[0x0090] = 1;
    boss_ram[0x0334] = 128;
    boss_ram[0x031a] = 201;

    let adapter = ContraAdapter::new(NesContraCoursePattern::ContraStage2);
    let mut obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&boss_ram, 50, ContraControls::default(), &mut obs)
        .unwrap();
    let non_zero_rays = obs
        .geometry
        .rays
        .iter()
        .filter(|r| r[0] > 0.5 && r[1] > 0.05)
        .count();
    let miss_rays = obs.geometry.rays.iter().filter(|r| r[0] < 0.5).count();
    assert!(
        non_zero_rays + miss_rays > 64,
        "indoor boss room player at Y=201 must stand above the floor (non_zero={non_zero_rays}, miss={miss_rays})"
    );
    assert_eq!(obs.self_goal[18], 1.0, "standing in boss room is grounded");

    // 2. Jumping in an indoor corridor (`PLAYER_JUMP_STATUS = 0x11`, Y=128) must report airborne (`0.0`).
    let mut jump_ram = [0_u8; 2048];
    jump_ram[0x0018] = 5;
    jump_ram[0x002c] = 4;
    jump_ram[0x0030] = 1;
    jump_ram[0x0040] = 1;
    jump_ram[0x0090] = 1;
    jump_ram[0x00a0] = 0x11; // jumping right
    jump_ram[0x0334] = 128;
    jump_ram[0x031a] = 128;

    let mut obs_air = CreatureObservation::default();
    adapter
        .encode_ram_into(&jump_ram, 60, ContraControls::default(), &mut obs_air)
        .unwrap();
    assert_eq!(
        obs_air.self_goal[18], 0.0,
        "airborne indoor jump must report grounded=0.0"
    );
    assert!(!ContraAdapter::is_ram_grounded(&jump_ram));
}

#[test]
fn contra_stage3_vertical_grid_keeps_partially_visible_edge_rows_for_all_phases() {
    let adapter = ContraAdapter::new(NesContraCoursePattern::ContraStage3);
    for phase_y in 0..16_u8 {
        let mut empty_ram = [0_u8; 2048];
        empty_ram[0x0018] = 5;
        empty_ram[0x002c] = 4;
        empty_ram[0x0030] = 2; // Stage 3 Waterfall
        empty_ram[0x0040] = 0;
        empty_ram[0x0041] = 1; // vertical scroll
        empty_ram[0x0090] = 1;
        empty_ram[0x00fc] = phase_y; // VERTICAL_SCROLL
        empty_ram[0x0334] = 128;
        empty_ram[0x031a] = 160;

        // Fill ONLY the BG_COLLISION_DATA row covering screen Y=223 (bottom visible edge).
        let mut solid_bottom_ram = empty_ram;
        let y_plus = 223_u16 + u16::from(phase_y);
        let y_adj = if y_plus >= 0xf0 {
            y_plus.wrapping_add(0x10)
        } else {
            y_plus
        };
        let row_part = ((y_adj as u8) >> 2) & 0x3c;
        let nt_off = if y_adj >= 0x100 { 0x40 } else { 0x00 };
        for col_byte in 0..4 {
            solid_bottom_ram[0x0680 + nt_off + usize::from(row_part | col_byte)] = 0b01_01_01_01;
        }
        assert_eq!(contra_bg_collision_code(&solid_bottom_ram, 128, 223), 1);

        let mut obs_empty = CreatureObservation::default();
        let mut obs_solid = CreatureObservation::default();
        adapter
            .encode_ram_into(&empty_ram, 10, ContraControls::default(), &mut obs_empty)
            .unwrap();
        adapter
            .encode_ram_into(
                &solid_bottom_ram,
                10,
                ContraControls::default(),
                &mut obs_solid,
            )
            .unwrap();
        assert_ne!(
            obs_empty.geometry.cells, obs_solid.geometry.cells,
            "Stage 3 bottom-edge terrain at Y=223 must be visible in cells for vertical phase {phase_y}"
        );
    }
}

#[test]
fn contra_classifies_destructible_stage3_rocks_and_filters_indoor_wall_explosions() {
    // 1. Stage 3 Falling Rock ($13, HP=5, shootable) must classify as shootable OtherSolid, not Sun.
    let mut ram3 = [0_u8; 2048];
    ram3[0x0018] = 5;
    ram3[0x002c] = 4;
    ram3[0x0030] = 2; // Stage 3 Waterfall
    ram3[0x0041] = 1;
    ram3[0x0090] = 1;
    ram3[0x0334] = 128;
    ram3[0x031a] = 140;
    ram3[0x04b8] = 2;
    ram3[0x0528] = 0x13; // Falling Rock
    ram3[0x0578] = 5; // destructible 5 HP
    ram3[0x0598] = 0x00; // bullets & player both collide
    ram3[0x033e] = 128;
    ram3[0x0324] = 96;

    let a3 = ContraAdapter::new(NesContraCoursePattern::ContraStage3);
    let mut obs3 = CreatureObservation::default();
    a3.encode_ram_into(&ram3, 20, ContraControls::default(), &mut obs3)
        .unwrap();
    let objs3: Vec<_> = obs3.objects.iter().filter(|r| r[0] > 0.5).collect();
    assert_eq!(objs3.len(), 1);
    assert!(
        objs3[0][ObjectKind::OtherSolid as usize] > 0.5,
        "destructible Stage 3 falling rock ($13) must encode as shootable OtherSolid"
    );
    assert!(
        objs3[0][16] > 0.5,
        "falling rock must remain a lethal hazard"
    );

    // 2. Base 1 wall destruction `$02` explosion slots (`state_width = 0x89`, `HP = 0xF0`)
    //    must NOT be emitted as `Planet` weapon pickups.
    let mut ram2 = [0_u8; 2048];
    ram2[0x0018] = 5;
    ram2[0x002c] = 4;
    ram2[0x0030] = 1; // Base 1
    ram2[0x0040] = 1;
    ram2[0x0090] = 1;
    ram2[0x0334] = 128;
    ram2[0x031a] = 168;
    for slot in 0..2 {
        ram2[0x04b8 + slot] = 6; // explosion routine
        ram2[0x0528 + slot] = 0x02;
        ram2[0x0578 + slot] = 0xf0;
        ram2[0x0598 + slot] = 0x89;
        ram2[0x033e + slot] = 112 + (slot as u8) * 32;
        ram2[0x0324 + slot] = 110;
    }

    let a2 = ContraAdapter::new(NesContraCoursePattern::ContraStage2);
    let mut obs2 = CreatureObservation::default();
    a2.encode_ram_into(&ram2, 30, ContraControls::default(), &mut obs2)
        .unwrap();
    let pickups: Vec<_> = obs2
        .objects
        .iter()
        .filter(|r| r[0] > 0.5 && r[ObjectKind::Planet as usize] > 0.5)
        .collect();
    assert!(
        pickups.is_empty(),
        "Base 1 `$02` wall-explosion slots must not be emitted as weapon pickups"
    );
}

#[test]
fn contra_progress_percent_is_order_invariant_and_accounts_for_review_slots() {
    use crate::remote::catalog::continuous_progress_percent_from_terms;

    let mix_a = [
        CoursePattern::NesContra(NesContraCoursePattern::ContraStage1),
        CoursePattern::NesContra(NesContraCoursePattern::ContraFullGame),
    ];
    let mix_b = [
        CoursePattern::NesContra(NesContraCoursePattern::ContraFullGame),
        CoursePattern::NesContra(NesContraCoursePattern::ContraStage1),
    ];
    let terms = [0.0, 7.0, 0.0, 0.0, 0.0, 1200.0];
    let pct_a = continuous_progress_percent_from_terms(
        CreatureTask::NesContra,
        2,
        None,
        &mix_a,
        false,
        terms,
        0.95,
    );
    let pct_b = continuous_progress_percent_from_terms(
        CreatureTask::NesContra,
        2,
        None,
        &mix_b,
        false,
        terms,
        0.95,
    );
    assert!(
        (pct_a - pct_b).abs() < 1e-9,
        "mixed Contra progress must be order-invariant ({pct_a} vs {pct_b})"
    );

    // On auto-curriculum T8 Gauntlet (multi-stage, cases=6 -> 4 primary 2-stage slots = 56 legs),
    // earning 28 primary legs reports 50%.
    let t8_pct = continuous_progress_percent_from_terms(
        CreatureTask::NesContra,
        6,
        Some(8),
        &[CoursePattern::NesContra(
            NesContraCoursePattern::ContraGauntlet,
        )],
        true,
        [0.0, 28.0, 0.0, 0.0, 0.0, 3000.0],
        0.95,
    );
    assert!(
        (t8_pct - 50.0).abs() < 0.1,
        "T8 Gauntlet with 28/56 primary legs should report 50%, got {t8_pct:.2}%"
    );

    // On auto-curriculum T9 Full Game (single-stage, cases=6 -> capped 3 effective = 2 primary 8-stage slots = 112 legs),
    // earning 56 primary legs reports 50%.
    let t9_pct = continuous_progress_percent_from_terms(
        CreatureTask::NesContra,
        6,
        Some(9),
        &[CoursePattern::NesContra(
            NesContraCoursePattern::ContraFullGame,
        )],
        true,
        [0.0, 56.0, 0.0, 0.0, 0.0, 6000.0],
        0.95,
    );
    assert!(
        (t9_pct - 50.0).abs() < 0.1,
        "T9 Full Game with 56/112 primary legs should report 50%, got {t9_pct:.2}%"
    );
}

#[test]
#[ignore = "Requires external local US NTSC contra.nes ROM"]
fn contra_real_rom_boots_all_8_stages_and_observes_cleanly() {
    let rom = contra::resolve_rom().expect("local contra.nes ROM available");
    let patterns = [
        (1_u8, NesContraCoursePattern::ContraStage1),
        (2, NesContraCoursePattern::ContraStage2),
        (3, NesContraCoursePattern::ContraStage3),
        (4, NesContraCoursePattern::ContraStage4),
        (5, NesContraCoursePattern::ContraStage5),
        (6, NesContraCoursePattern::ContraStage6),
        (7, NesContraCoursePattern::ContraStage7),
        (8, NesContraCoursePattern::ContraStage8),
    ];

    for (stage, pattern) in patterns {
        let case = NesContraCase::seeded(7, pattern, false);
        let mut ep = NesEpisode::new_contra_with_rom(
            case,
            EpisodeDriver::Scripted,
            VideoOutput::Disabled,
            Arc::clone(&rom),
        )
        .unwrap_or_else(|e| panic!("Stage {stage} failed to boot: {e}"));

        assert!(
            ep.controls_active(),
            "Stage {stage} should hand over in active play"
        );
        let ram = ep.machine().bus().ram();
        assert_eq!(
            ram[0x0030],
            stage - 1,
            "Stage {stage} CURRENT_LEVEL mismatch"
        );

        let mut obs = CreatureObservation::default();
        ep.observation_into(&mut obs).unwrap();
        let active_cells = obs.geometry.cells.iter().filter(|c| c[0] > 0.0).count();
        let hit_rays = obs.geometry.rays.iter().filter(|r| r[0] > 0.5).count();
        assert!(
            hit_rays > 0,
            "Stage {stage} polar rays should hit stage surfaces"
        );

        // Step 360 frames on indoor Stage 2 (to clear the $F0 core shutter delay) and 240 elsewhere.
        let steps = if stage == 2 { 360 } else { 240 };
        let mut last_prog = ep.progress();
        for _ in 0..steps {
            last_prog = ep.step_headless_action(CreatureAction::Contra(ContraControls::default()));
            if last_prog.outcome.is_some() {
                break;
            }
            ep.observation_into(&mut obs).unwrap();
        }
        eprintln!(
            "Stage {stage} ({}) OK: pos=({},{}) cells={active_cells} hit_rays={hit_rays}/128 tick={} xng={} milli={} outcome={:?} indoor={} vert={}",
            pattern.slug(),
            ep.machine().bus().ram()[0x0334],
            ep.machine().bus().ram()[0x031a],
            last_prog.tick,
            last_prog.crossings,
            last_prog.crossing_milli,
            last_prog.outcome,
            obs.contra_extras[8],
            obs.contra_extras[9],
        );
    }

    // End-to-end 2-generation Trainer + resume smoke check with contra_controls_v1.
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = TrainerConfig::nes_contra(None);
    cfg.population = 4;
    cfg.islands = 2;
    cfg.cases_per_generation = 1;
    cfg.generations = 2;
    cfg.workers = 2;
    let mut trainer = Trainer::new(cfg, dir.path().to_path_buf()).unwrap();
    let g1 = trainer.run_generation().unwrap();
    assert_eq!(g1.summary().generation, 1);
    assert!(g1.summary().config.rom_identity.is_some());
    assert_eq!(g1.best.case.task(), CreatureTask::NesContra);
    g1.best.validate_replay().unwrap();
    drop(trainer);

    let mut resumed = Trainer::resume(dir.path().to_path_buf()).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.summary().generation, 2);
    g2.best.validate_replay().unwrap();
    eprintln!(
        "Contra Trainer smoke OK: gen1={:?} gen2={:?} rom_id={:?}",
        g1.summary().best_terms,
        g2.summary().best_terms,
        g2.summary().config.rom_identity
    );
}

#[test]
fn smb2_controls_case_serde_and_curriculum_sampling_cover_all_20_stages_and_4_characters() {
    let neutral = Smb2Adapter::controls_to_nes_buttons(Smb2Controls::default());
    assert_eq!(neutral, ControllerButtons::NONE);

    let full = Smb2Adapter::controls_to_nes_buttons(Smb2Controls {
        move_x_milli: 1000,
        move_y_milli: 1000,
        jump: true,
        action: true,
    });
    assert_eq!(
        full,
        ControllerButtons::RIGHT
            | ControllerButtons::UP
            | ControllerButtons::A
            | ControllerButtons::B
    );

    let duck_left = Smb2Adapter::controls_to_nes_buttons(Smb2Controls {
        move_x_milli: -800,
        move_y_milli: -600,
        jump: false,
        action: false,
    });
    assert_eq!(duck_left, ControllerButtons::LEFT | ControllerButtons::DOWN);

    let deadzone = Smb2Adapter::controls_to_nes_buttons(Smb2Controls {
        move_x_milli: 250,
        move_y_milli: -250,
        jump: false,
        action: false,
    });
    assert_eq!(deadzone, ControllerButtons::NONE);

    assert_eq!(NesSmb2CoursePattern::ALL.len(), 10);
    for (idx, pattern) in NesSmb2CoursePattern::ALL.into_iter().enumerate() {
        assert_eq!(pattern.tier(), idx as u8);
        assert_eq!(NesSmb2CoursePattern::from_tier(idx as u8), Some(pattern));
        let unified = CoursePattern::NesSmb2(pattern);
        assert_eq!(CoursePattern::parse_slug(pattern.slug()), Some(unified));
        assert_eq!(unified.task(), CreatureTask::NesSmb2);
        assert_eq!(unified.curriculum_tier(), Some(idx as u8));
    }

    // Verify all 20 levels (`0..20`) are covered across the 10 tiers.
    let mut covered = [false; 20];
    for pattern in NesSmb2CoursePattern::ALL {
        for seed in 0..256_u64 {
            let lvl = pattern.start_level_index(seed);
            assert!(lvl < 20, "out-of-range SMB2 level index {lvl}");
            covered[usize::from(lvl)] = true;
        }
    }
    assert!(
        covered.iter().all(|&c| c),
        "curriculum tiers must cover all 20 SMB2 levels (covered={covered:?})"
    );
    assert_eq!(NesSmb2CoursePattern::level_to_world_stage(0), (0, 0)); // 1-1
    assert_eq!(NesSmb2CoursePattern::level_to_world_stage(18), (6, 0)); // 7-1
    assert_eq!(NesSmb2CoursePattern::level_to_world_stage(19), (6, 1)); // 7-2

    // Verify deterministic 4-character rotation covers Mario, Princess, Toad, Luigi.
    let mut chars = [0_usize; 4];
    for seed in 0..400_u64 {
        let ch = NesSmb2CoursePattern::start_character(seed);
        assert!(ch < 4);
        chars[usize::from(ch)] += 1;
    }
    for (idx, count) in chars.iter().enumerate() {
        assert!(
            *count >= 60,
            "character {idx} ({}) under-represented: {count}/400",
            NesSmb2CoursePattern::character_name(idx as u8)
        );
    }

    // CreatureCase JSON round-trip.
    let case = CreatureCase::NesSmb2(NesSmb2Case::seeded(
        99,
        NesSmb2CoursePattern::Smb2Desert,
        false,
    ));
    let json = serde_json::to_string(&case).unwrap();
    let decoded: CreatureCase = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, case);
    assert_eq!(decoded.task(), CreatureTask::NesSmb2);
}

#[test]
fn smb2_tile_lookup_solidness_and_16_scroll_phases_cover_horiz_vert_and_subspace() {
    // 1. Exact TileSolidnessTable checks.
    assert!(!smb2_is_tile_solid_top(0x00));
    assert!(!smb2_is_tile_solid_all(0x00));
    assert!(smb2_is_tile_solid_top(0x12)); // group 0 top-only platform
    assert!(!smb2_is_tile_solid_all(0x12));
    assert!(smb2_is_tile_solid_all(0x18)); // group 0 solid all sides
    assert!(smb2_is_tile_solid_top(0x18));
    assert!(smb2_is_tile_solid_top(0x60)); // group 1 top-only platform
    assert!(!smb2_is_tile_solid_all(0x60));
    assert!(smb2_is_tile_solid_all(0x69)); // group 1 solid block
    assert!(smb2_is_tile_solid_top(0x91)); // group 2 top-only platform
    assert!(!smb2_is_tile_solid_all(0x91));
    assert!(smb2_is_tile_solid_all(0x98)); // group 2 solid all sides
    assert!(smb2_is_tile_solid_top(0xca)); // group 3 top-only platform
    assert!(!smb2_is_tile_solid_all(0xca));
    assert!(smb2_is_tile_solid_all(0xd5)); // group 3 solid all sides

    // Exact 10-entry US NTSC ClimbableTiles membership across all 256 tiles (no `$C1`).
    let expected_climbable = [
        0x07_u8, 0x17, 0x80, 0x81, 0x94, 0x95, 0xc2, 0xc3, 0xc4, 0xd4,
    ];
    let actual_climbable: Vec<u8> = (0..=255_u8)
        .filter(|&t| smb2_is_tile_climbable(t))
        .collect();
    assert_eq!(
        actual_climbable, expected_climbable,
        "ClimbableTiles must match the exact 10-entry US NTSC ROM table"
    );

    // 2. Horizontal PRG-RAM tilemap lookup (`page * 240 + row * 16 + col`).
    let mut ram = [0_u8; 2048];
    let mut prg_ram = [0_u8; 8192];
    ram[0x00ec] = 1; // horizontal
    ram[0x053f] = 3; // 4 pages (0..=3)
    prg_ram[2 * 240 + 10 * 16 + 5] = 0x45;
    assert_eq!(
        smb2_tile_at(&ram, &prg_ram, 2 * 256 + 5 * 16 + 4, 10 * 16 + 8),
        0x45
    );

    // 3. Vertical PRG-RAM tilemap lookup wraps at 240 px per vertical page.
    ram[0x00ec] = 0; // vertical
    ram[0x053f] = 4;
    prg_ram[3 * 240 + 2 * 16 + 9] = 0x55;
    assert_eq!(
        smb2_tile_at(&ram, &prg_ram, 9 * 16 + 2, 3 * 240 + 2 * 16 + 6),
        0x55
    );

    // 4. Subspace / Jar reads CPU RAM `$0700..$07EF`.
    ram[0x0628] = 1; // InSubspaceOrJar
    ram[0x0700 + 12 * 16 + 7] = 0x44;
    assert_eq!(smb2_tile_at(&ram, &prg_ram, 7 * 16 + 3, 12 * 16 + 1), 0x44);

    // 5. All 16 sub-tile scroll phases keep visible bottom-edge solid tiles in polar cells.
    let adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_1);
    for phase in 0..16_i32 {
        let mut r = [0_u8; 2048];
        let p_empty = [0_u8; 8192];
        r[0x06f3] = 1;
        r[0x0100] = 0xc0;
        r[0x04ae] = 1;
        r[0x00ec] = 0; // vertical so Y scroll phase shifts
        r[0x053f] = 3;
        r[0x00ca] = 0;
        r[0x00cb] = phase as u8;
        r[0x0428] = 128;
        r[0x042b] = 160;
        r[0x0028] = 128;
        r[0x0032] = (160 + phase) as u8;
        r[0x04c2] = 0x1f;
        r[0x054c] = 0xb4_u8;
        r[0x0557] = 0x18;

        // Place a solid floor row covering screen Y=223 (world Y = 223 + phase).
        let mut p_solid = p_empty;
        let wy = 223 + phase;
        let page = (wy / 240) as usize;
        let row = ((wy % 240) / 16) as usize;
        for col in 0..16 {
            p_solid[page * 240 + row * 16 + col] = 0x69;
        }
        assert_eq!(smb2_tile_at(&r, &p_solid, 128, wy), 0x69);

        let mut obs_empty = CreatureObservation::default();
        let mut obs_solid = CreatureObservation::default();
        adapter
            .encode_ram_into(&r, &p_empty, 10, Smb2Controls::default(), &mut obs_empty)
            .unwrap();
        adapter
            .encode_ram_into(&r, &p_solid, 10, Smb2Controls::default(), &mut obs_solid)
            .unwrap();
        assert_ne!(
            obs_empty.geometry.cells, obs_solid.geometry.cells,
            "bottom-edge terrain at screen Y=223 must appear in cells for vertical phase {phase}"
        );
    }
}

#[test]
fn smb2_ram_encoding_classifies_sprites_flags46e_items_and_character_traits() {
    let mut ram = [0_u8; 2048];
    let mut prg_ram = [0_u8; 8192];
    ram[0x06f3] = 1; // GameMilestoneCounter
    ram[0x0100] = 0xc0; // Gameplay
    ram[0x04ae] = 1; // AreaInitialized
    ram[0x00ec] = 1; // Horizontal
    ram[0x053f] = 2; // 3 pages
    ram[0x008f] = 1; // Princess
    ram[0x0028] = 80;
    ram[0x0032] = 160;
    ram[0x0428] = 80;
    ram[0x042b] = 160;
    ram[0x009c] = 1; // HoldingItem (carrying slot 4, not slot 0)
    ram[0x042d] = 4; // CarriedObjIndex
    ram[0x009d] = 1; // Facing right
    ram[0x04c2] = 0x1f; // 2 HP
    ram[0x04c9] = 45; // Float timer remaining
    ram[0x04ca] = 60; // Full crouch charge
    ram[0x054c] = 0xb4_u8; // Jump
    ram[0x0553] = 90; // Princess JumpFloatLength
    ram[0x0557] = 0x18; // Run speed
    ram[0x04b5] = 0x30; // Hawkmouth fully open (B2:$8DC3)
    ram[0x04b8] = 1; // BossBeaten

    // Slot 0: Rideable Shyguy (`$01`, flags46E = 0x00 -> rideable & liftable -> OtherSolid)
    ram[0x0051] = 1;
    ram[0x0090] = 0x01;
    ram[0x0029] = 140;
    ram[0x0033] = 160;
    ram[0x046e] = 0x00;

    // Slot 1: Top-damage spiky enemy (`$06` Pokey, flags46E = 0x01 -> Sun hazard)
    ram[0x0051 + 1] = 1;
    ram[0x0090 + 1] = 0x06;
    ram[0x0029 + 1] = 176;
    ram[0x0033 + 1] = 160;
    ram[0x046e + 1] = 0x01;

    // Slot 2: Key (`$3D` -> Planet pickup)
    ram[0x0051 + 2] = 1;
    ram[0x0090 + 2] = 0x3d;
    ram[0x0029 + 2] = 112;
    ram[0x0033 + 2] = 144;

    // Slot 3: Crystal Ball (`$44` -> ClockExit goal)
    ram[0x0051 + 3] = 1;
    ram[0x0090 + 3] = 0x44;
    ram[0x0029 + 3] = 208;
    ram[0x0033 + 3] = 160;

    // Climbable vine tile (`$80` -> ClockEntrance).
    prg_ram[10 * 16 + 4] = 0x80;

    let adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_1);
    let mut obs = CreatureObservation::default();
    adapter
        .encode_ram_into(
            &ram,
            &prg_ram,
            60,
            Smb2Controls {
                move_x_milli: 1000,
                move_y_milli: -500,
                jump: true,
                action: false,
            },
            &mut obs,
        )
        .unwrap();

    assert!((obs.self_goal[27] - 1.0).abs() < 1e-4);
    assert!((obs.self_goal[28] + 0.5).abs() < 1e-4);
    assert_eq!(obs.self_goal[29], 1.0);
    assert_eq!(obs.self_goal[30], 0.0);

    assert_eq!(obs.smb2_extras[0], 1.0); // holding_item
    assert_eq!(obs.smb2_extras[1], 1.0); // crouch_charge
    assert!((obs.smb2_extras[2] - 0.5).abs() < 1e-4); // float_remaining
    assert_eq!(obs.smb2_extras[6], 1.0); // is_horizontal
    assert_eq!(obs.smb2_extras[10], 1.0); // boss_beaten
    assert_eq!(obs.smb2_extras[11], 1.0); // hawkmouth_open
    assert_eq!(obs.smb2_extras[12], 1.0); // Princess char_float_ability
    assert_eq!(obs.smb2_extras[13], 1.0); // facing_x right

    let present: Vec<_> = obs.objects.iter().filter(|r| r[0] > 0.5).collect();
    assert!(
        present
            .iter()
            .any(|r| r[ObjectKind::OtherSolid as usize] > 0.5),
        "rideable Shyguy must encode as OtherSolid"
    );
    assert!(
        present
            .iter()
            .any(|r| r[ObjectKind::Sun as usize] > 0.5 && r[16] > 0.5),
        "top-damage enemy (`flags46E & 1`) must encode as Sun hazard"
    );
    assert!(
        present.iter().any(|r| r[ObjectKind::Planet as usize] > 0.5),
        "Key must encode as Planet pickup"
    );
    assert!(
        present
            .iter()
            .any(|r| r[ObjectKind::ClockExit as usize] > 0.5),
        "Crystal Ball must encode as ClockExit"
    );
    assert!(
        present
            .iter()
            .any(|r| r[ObjectKind::ClockEntrance as usize] > 0.5),
        "Climbable vine must encode as ClockEntrance"
    );

    // Dead-frame `$FF` PlayerHealth underflow must clamp to 0.0 rather than 1.0.
    ram[0x04c2] = 0xff;
    ram[0x009d] = 0; // facing left
    let mut obs_dead_hp = CreatureObservation::default();
    adapter
        .encode_ram_into(
            &ram,
            &prg_ram,
            61,
            Smb2Controls::default(),
            &mut obs_dead_hp,
        )
        .unwrap();
    assert_eq!(
        obs_dead_hp.self_goal[17], 0.0,
        "dead $FF health must clamp to 0.0"
    );
    assert_eq!(
        obs_dead_hp.smb2_extras[13], -1.0,
        "PlayerDirection=0 is facing left"
    );
}

#[test]
fn smb2_progress_tracks_areas_anti_bounce_boss_x3_non_early_clear_and_warp_disallow() {
    let mut ram = [0_u8; 2048];
    let prg_ram = [0_u8; 8192];
    ram[0x06f3] = 1; // GameMilestoneCounter
    ram[0x0100] = 0xc0; // Gameplay
    ram[0x04ae] = 1; // AreaInitialized
    ram[0x04ed] = 2; // ExtraLives
    ram[0x0531] = 2; // Level 2 = World 1-3 (has Birdo -> Mouser!)
    ram[0x0532] = 0; // Area 0
    ram[0x00ec] = 1; // horizontal
    ram[0x053f] = 4;
    ram[0x0028] = 32;
    ram[0x0032] = 160;
    ram[0x0428] = 32;
    ram[0x042b] = 160;

    let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_3);
    adapter.reset_from_ram(&ram, &prg_ram);

    // Move right and transition into Area 1 -> earns area bonus.
    ram[0x0014] = 2;
    let p_a0 = adapter.update_from_ram(&ram, &prg_ram, 100);
    ram[0x0532] = 1; // Area 1
    ram[0x0014] = 0;
    let p_a1 = adapter.update_from_ram(&ram, &prg_ram, 120);
    assert!(
        (p_a1.crossings, p_a1.crossing_milli) > (p_a0.crossings, p_a0.crossing_milli),
        "entering a new main area must advance progress"
    );

    // Bouncing back to Area 0, walking around, and re-entering Area 1 must NOT farm progress!
    ram[0x0532] = 0;
    ram[0x0014] = 1;
    let _ = adapter.update_from_ram(&ram, &prg_ram, 130);
    ram[0x0014] = 2;
    let _ = adapter.update_from_ram(&ram, &prg_ram, 135);
    ram[0x0532] = 1;
    ram[0x0014] = 0;
    let p_bounce = adapter.update_from_ram(&ram, &prg_ram, 140);
    assert_eq!(
        (p_bounce.crossings, p_bounce.crossing_milli),
        (p_a1.crossings, p_a1.crossing_milli),
        "re-entering and re-walking already-visited areas must not farm area bonuses or travel progress"
    );

    // On 1-3, Birdo defeat + Crystal pickup (`$04B5 > 0`) + HawkmouthClosing (`$04B4 = 1`)
    // leads into Mouser's World Boss room, NOT stage clear, and MUST NOT suppress Mouser HP credit!
    ram[0x0051] = 1;
    ram[0x0090] = 0x1c; // Enemy_Birdo
    ram[0x0465] = 2;
    let _ = adapter.update_from_ram(&ram, &prg_ram, 150);
    ram[0x0465] = 0;
    let _ = adapter.update_from_ram(&ram, &prg_ram, 160);
    ram[0x0051] = 0;
    ram[0x04b8] = 1; // BossBeaten (Birdo)
    ram[0x04b5] = 16; // Crystal grabbed / Hawkmouth open
    let _ = adapter.update_from_ram(&ram, &prg_ram, 180);
    ram[0x04b4] = 1; // HawkmouthClosing
    ram[0x0627] = 1; // DoAreaTransition
    let p_hawk = adapter.update_from_ram(&ram, &prg_ram, 200);
    assert_eq!(
        p_hawk.outcome, None,
        "X-3 Birdo Hawkmouth transition into World Boss room must NOT early-clear"
    );

    // Enter Mouser boss room (Area 2) AFTER grabbing the crystal and deal hits over >stall_ticks:
    // every single hit must strictly advance progress (crystal must not mask World Boss credit).
    ram[0x04b4] = 0;
    ram[0x04b5] = 0;
    ram[0x04b8] = 0;
    ram[0x0627] = 0;
    ram[0x0532] = 2;
    ram[0x0051] = 1; // Alive
    ram[0x0090] = 0x1d; // Enemy_Mouser boss
    ram[0x0465] = 2; // 3 hits remaining (2 -> 1 -> 0 -> dead)
    let mut prev_prog = {
        let p = adapter.update_from_ram(&ram, &prg_ram, 250);
        (p.crossings, p.crossing_milli)
    };
    let mut tick = 250_u64;
    for hp in [1_u8, 0] {
        for _ in 0..250 {
            tick += 1;
            let mid = adapter.update_from_ram(&ram, &prg_ram, tick);
            assert_eq!(mid.outcome, None, "active boss fight must not stall");
        }
        tick += 1;
        ram[0x0465] = hp;
        let hit = adapter.update_from_ram(&ram, &prg_ram, tick);
        let cur_prog = (hit.crossings, hit.crossing_milli);
        assert!(
            cur_prog > prev_prog,
            "Mouser HP drop to {hp} after Crystal pickup must strictly advance progress ({prev_prog:?} -> {cur_prog:?})"
        );
        prev_prog = cur_prog;
    }

    // Defeating Mouser awards the boss-beaten bonus, and true stage clear increments durable
    // `CharacterLevelsCompleted` (`$062D..$0630`) even when transient `GameMode` is already 0!
    ram[0x0051] = 0;
    ram[0x04b8] = 1; // BossBeaten
    let p_mouser_dead = adapter.update_from_ram(&ram, &prg_ram, tick + 10);
    assert!(
        (p_mouser_dead.crossings, p_mouser_dead.crossing_milli) > prev_prog,
        "Mouser defeat must advance progress"
    );
    ram[0x04ec] = 0; // GameMode already cleared within the frame!
    ram[0x062d] = 1; // CharacterLevelsCompleted[Mario] incremented by EndOfLevel
    let cleared = adapter.update_from_ram(&ram, &prg_ram, tick + 20);
    assert_eq!(
        cleared.outcome,
        Some(ClockDuckOutcome::Exited),
        "durable CharacterLevelsCompleted increment must credit stage clear even with GameMode==0"
    );

    // Warp Jar disallow: (a) persistent jar descent (`PlayerState==4 && InJarType==0`) terminates
    // immediately as TimedOut, and (b) an unexpected level jump without clear evidence also does.
    let mut warp_ram = [0_u8; 2048];
    warp_ram[0x06f3] = 1;
    warp_ram[0x0100] = 0xc0;
    warp_ram[0x04ae] = 1;
    warp_ram[0x04ed] = 2;
    warp_ram[0x0531] = 1; // 1-2
    let mut warp_adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2World1);
    warp_adapter.reset_from_ram(&warp_ram, &prg_ram);
    warp_ram[0x0050] = 4; // PlayerState_GoingDownJar
    warp_ram[0x04ee] = 0; // InJarType == 0 (Warp Jar)
    let warped_jar = warp_adapter.update_from_ram(&warp_ram, &prg_ram, 50);
    assert_eq!(
        warped_jar.outcome,
        Some(ClockDuckOutcome::TimedOut),
        "entering a Warp Jar (`PlayerState==4 && InJarType==0`) must terminate as TimedOut"
    );

    let mut jump_ram = [0_u8; 2048];
    jump_ram[0x06f3] = 1;
    jump_ram[0x0100] = 0xc0;
    jump_ram[0x04ae] = 1;
    jump_ram[0x04ed] = 2;
    jump_ram[0x0531] = 1; // 1-2
    let mut jump_adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2World1);
    jump_adapter.reset_from_ram(&jump_ram, &prg_ram);
    jump_ram[0x0531] = 9; // warped directly to 4-1 without CharacterLevelsCompleted advancing!
    let warped_jump = jump_adapter.update_from_ram(&jump_ram, &prg_ram, 60);
    assert_eq!(
        warped_jump.outcome,
        Some(ClockDuckOutcome::TimedOut),
        "unexpected level change without verified clear evidence must terminate as TimedOut"
    );
}

#[test]
fn smb2_fryguy_split_and_wart_hp_and_live_area_refresh_and_dynamic_goal_work() {
    let prg_ram = [0_u8; 8192];

    // 1. Fryguy (`0x2A` main -> `0x2B` 4 split flames): every single hit on main Fryguy AND
    //    every single extinguished split flame (`$04F8`: 3 -> 2 -> 1 -> 0 -> dead) must advance
    //    progress without double-counting the 4 `0x2B` sprites alongside `$04F8`.
    let mut ram = [0_u8; 2048];
    ram[0x06f3] = 1;
    ram[0x0100] = 0xc0;
    ram[0x04ae] = 1;
    ram[0x04ed] = 2;
    ram[0x0531] = 11; // 4-3
    ram[0x0532] = 4;
    ram[0x0051] = 1;
    ram[0x0090] = 0x2a; // Enemy_Fryguy main
    ram[0x0465] = 4; // 5 hits remaining (4..=0)
    let mut fry_adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2Ice);
    fry_adapter.reset_from_ram(&ram, &prg_ram);
    let mut prev = {
        let p = fry_adapter.update_from_ram(&ram, &prg_ram, 10);
        (p.crossings, p.crossing_milli)
    };
    for (step, hp) in [3_u8, 2, 1, 0].into_iter().enumerate() {
        ram[0x0465] = hp;
        let p = fry_adapter.update_from_ram(&ram, &prg_ram, 20 + step as u64 * 10);
        let cur = (p.crossings, p.crossing_milli);
        assert!(cur > prev, "Fryguy main HP {hp} must advance progress");
        prev = cur;
    }
    // Split into 4 `FryguySplit` (`0x2B`) sprites with EnemyHP=0 and `FryguySplitFlames` (`$04F8`) = 3.
    for slot in 0..4 {
        ram[0x0051 + slot] = 1;
        ram[0x0090 + slot] = 0x2b;
        ram[0x0465 + slot] = 0;
    }
    ram[0x04f8] = 3; // 4 flames remaining (`3 + 1`)
    let p_split = fry_adapter.update_from_ram(&ram, &prg_ram, 80);
    let cur = (p_split.crossings, p_split.crossing_milli);
    assert!(
        cur > prev,
        "completing Fryguy main phase into split must advance progress"
    );
    prev = cur;
    for (idx, rem_flames) in [2_u8, 1, 0].into_iter().enumerate() {
        ram[0x0051 + idx] = 0; // flame extinguished
        ram[0x04f8] = rem_flames;
        let p = fry_adapter.update_from_ram(&ram, &prg_ram, 100 + idx as u64 * 20);
        let cur = (p.crossings, p.crossing_milli);
        assert!(
            cur > prev,
            "extinguishing Fryguy split flame (FryguySplitFlames={rem_flames}) must strictly advance progress ({prev:?} -> {cur:?})"
        );
        prev = cur;
    }

    // 2. Wart (`0x2C`): native initial `EnemyHP = 6`, dies when `EnemyHP == 0`.
    let mut wart_ram = [0_u8; 2048];
    wart_ram[0x06f3] = 1;
    wart_ram[0x0100] = 0xc0;
    wart_ram[0x04ae] = 1;
    wart_ram[0x04ed] = 2;
    wart_ram[0x0531] = 19; // 7-2
    wart_ram[0x0532] = 5;
    wart_ram[0x0051] = 1;
    wart_ram[0x0090] = 0x2c; // Enemy_Wart
    wart_ram[0x0465] = 6;
    let mut wart_adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2LateGame);
    wart_adapter.reset_from_ram(&wart_ram, &prg_ram);
    let mut w_prev = {
        let p = wart_adapter.update_from_ram(&wart_ram, &prg_ram, 10);
        (p.crossings, p.crossing_milli)
    };
    for hp in (0..6_u8).rev() {
        wart_ram[0x0465] = hp;
        let p = wart_adapter.update_from_ram(&wart_ram, &prg_ram, 20 + u64::from(6 - hp) * 10);
        let cur = (p.crossings, p.crossing_milli);
        assert!(
            cur > w_prev,
            "Wart HP drop to {hp} must strictly advance progress ({w_prev:?} -> {cur:?})"
        );
        w_prev = cur;
    }

    // 3. `sync_live_area_from_ram` updates area exits cleanly for live play (N1).
    let mut live_ram = [0_u8; 2048];
    let mut live_prg = [0_u8; 8192];
    live_ram[0x06f3] = 1;
    live_ram[0x0100] = 0xc0;
    live_ram[0x04ae] = 1;
    live_ram[0x00ec] = 1;
    live_ram[0x053f] = 1;
    live_ram[0x0532] = 0; // Area 0: door on the left (col 1, x=24)
    live_ram[0x0028] = 160;
    live_ram[0x0032] = 160;
    live_ram[0x0428] = 160;
    live_ram[0x042b] = 160;
    live_ram[0x04c2] = 0x1f;
    live_ram[0x054c] = 0xb4_u8;
    live_ram[0x0557] = 0x18;
    live_prg[10 * 16 + 1] = 0x51; // door to the left of player
    let mut live_adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_1);
    live_adapter.reset_from_ram(&live_ram, &live_prg);
    let mut obs_a0 = CreatureObservation::default();
    live_adapter
        .encode_ram_into(
            &live_ram,
            &live_prg,
            1,
            Smb2Controls::default(),
            &mut obs_a0,
        )
        .unwrap();
    assert!(obs_a0.self_goal[0] < 0.0, "Area 0 door is to the left");

    // Transition to Area 1 where the door is to the right (page 1 col 12, x=456).
    live_prg.fill(0);
    live_prg[240 + 10 * 16 + 12] = 0x51;
    live_ram[0x0532] = 1;
    live_adapter.sync_live_area_from_ram(&live_ram, &live_prg);
    let mut obs_a1 = CreatureObservation::default();
    live_adapter
        .encode_ram_into(
            &live_ram,
            &live_prg,
            2,
            Smb2Controls::default(),
            &mut obs_a1,
        )
        .unwrap();
    assert!(
        obs_a1.self_goal[0] > 0.0,
        "sync_live_area_from_ram must refresh goal to point right in Area 1 (got {})",
        obs_a1.self_goal[0]
    );
}

#[test]
fn smb2_rom_detection_and_identity_verification_work() {
    use engine_nes::CartridgeImage;

    // Build a valid synthetic US NTSC SMB2 (Mapper 4 / MMC3, 128 KiB PRG, 128 KiB CHR)
    // carrying both PRG bank F signatures.
    let mut bytes = vec![0_u8; 16 + 131_072 + 131_072];
    bytes[0..4].copy_from_slice(b"NES\x1a");
    bytes[4] = 8; // 8 * 16 KiB = 128 KiB PRG
    bytes[5] = 16; // 16 * 8 KiB = 128 KiB CHR
    bytes[6] = 0x40; // Mapper 4 (MMC3)
    bytes[16 + 0x1e012..16 + 0x1e01a]
        .copy_from_slice(&[0x00, 0x03, 0x06, 0x09, 0x0c, 0x0f, 0x12, 0x14]);
    bytes[16 + 0x1f64e..16 + 0x1f65a].copy_from_slice(&[
        0x01, 0x43, 0x80, 0xc0, 0x12, 0x60, 0x91, 0xca, 0x18, 0x69, 0x98, 0xd5,
    ]);

    let img = Arc::new(CartridgeImage::parse(&bytes).unwrap());
    assert!(is_smb2_cartridge(&img, None));

    // A generic Mapper 4 cartridge without SMB2 signatures is rejected even if named `smb2.nes`.
    let mut other = bytes.clone();
    other[16 + 0x1f64e..16 + 0x1f65a].fill(0);
    let other_img = CartridgeImage::parse(&other).unwrap();
    assert!(!is_smb2_cartridge(&other_img, Some("smb3.nes")));
    assert!(!is_smb2_cartridge(&other_img, Some("smb2.nes")));

    let id = format_smb2_rom_identity(img.identity());
    assert!(verify_smb2_rom_identity(&img, &id).is_ok());
    assert!(verify_smb2_rom_identity(&img, "262160:0000000000000000").is_err());

    let dir = tempfile::tempdir().unwrap();
    let fake_path = dir.path().join("fake_smb2.nes");
    std::fs::write(&fake_path, &other).unwrap();
    assert!(
        smb2::resolve_rom_for_run_in_dir(Some(&fake_path), None, None, None).is_err(),
        "blank Mapper 4 ROM must be rejected as an explicit SMB2 ROM"
    );

    let falling_path = dir.path().join("falling.nes");
    std::fs::write(&falling_path, scenario_falling::FALLING_ROM).unwrap();
    assert!(
        smb2::resolve_rom_for_run_in_dir(Some(&falling_path), None, None, None).is_err(),
        "Mapper 0 ROM must be rejected as an explicit SMB2 ROM"
    );

    std::fs::write(dir.path().join("smb2.nes"), &bytes).unwrap();
    let found = discover_smb2_rom_in_dir_matching(dir.path(), Some(&id)).unwrap();
    assert_eq!(format_smb2_rom_identity(found.identity()), id);
}

#[test]
fn smb2_progress_percent_is_order_invariant_and_accounts_for_review_slots() {
    use crate::remote::catalog::continuous_progress_percent_from_terms;

    let mix_a = [
        CoursePattern::NesSmb2(NesSmb2CoursePattern::Smb2_1_1),
        CoursePattern::NesSmb2(NesSmb2CoursePattern::Smb2FullGame),
    ];
    let mix_b = [
        CoursePattern::NesSmb2(NesSmb2CoursePattern::Smb2FullGame),
        CoursePattern::NesSmb2(NesSmb2CoursePattern::Smb2_1_1),
    ];
    let terms = [0.0, 14.0, 0.0, 0.0, 0.0, 1200.0];
    let pct_a = continuous_progress_percent_from_terms(
        CreatureTask::NesSmb2,
        2,
        None,
        &mix_a,
        false,
        terms,
        0.95,
    );
    let pct_b = continuous_progress_percent_from_terms(
        CreatureTask::NesSmb2,
        2,
        None,
        &mix_b,
        false,
        terms,
        0.95,
    );
    assert!(
        (pct_a - pct_b).abs() < 1e-9,
        "mixed SMB2 progress must be order-invariant ({pct_a} vs {pct_b})"
    );

    // T3 World 1 (single-stage SMB2, cases=6 -> capped 4 effective = 3 primary 3-stage slots = 63 legs).
    let t3_pct = continuous_progress_percent_from_terms(
        CreatureTask::NesSmb2,
        6,
        Some(3),
        &[CoursePattern::NesSmb2(NesSmb2CoursePattern::Smb2World1)],
        true,
        [0.0, 31.5, 0.0, 0.0, 0.0, 3000.0],
        0.95,
    );
    assert!(
        (t3_pct - 50.0).abs() < 0.1,
        "T3 World 1 with 31.5/63 primary legs should report 50%, got {t3_pct:.2}%"
    );

    // T9 Full Game (single-stage SMB2, cases=6 -> capped 4 effective = 3 primary 20-stage slots = 420 legs).
    let t9_pct = continuous_progress_percent_from_terms(
        CreatureTask::NesSmb2,
        6,
        Some(9),
        &[CoursePattern::NesSmb2(NesSmb2CoursePattern::Smb2FullGame)],
        true,
        [0.0, 210.0, 0.0, 0.0, 0.0, 6000.0],
        0.95,
    );
    assert!(
        (t9_pct - 50.0).abs() < 0.1,
        "T9 Full Game with 210/420 primary legs should report 50%, got {t9_pct:.2}%"
    );

    // Tier 1 single-stage NES capping: SMB2 caps to 4 effective (3 primary -> 21 legs -> half 10.5),
    // Contra caps to 3 effective (2 primary -> 14 legs -> half 7.0), independent of higher configured cases.
    for cases in [8_usize, 32] {
        let smb2_t1 = continuous_progress_percent_from_terms(
            CreatureTask::NesSmb2,
            cases,
            Some(1),
            &[CoursePattern::NesSmb2(NesSmb2CoursePattern::Smb2_1_2)],
            true,
            [0.0, 10.5, 0.0, 0.0, 0.0, 1200.0],
            0.95,
        );
        assert!(
            (smb2_t1 - 50.0).abs() < 0.1,
            "SMB2 Tier 1 with cases={cases} and 10.5/21 primary legs must report 50%, got {smb2_t1:.2}%"
        );
        let contra_t1 = continuous_progress_percent_from_terms(
            CreatureTask::NesContra,
            cases,
            Some(1),
            &[CoursePattern::NesContra(
                NesContraCoursePattern::ContraStage2,
            )],
            true,
            [0.0, 7.0, 0.0, 0.0, 0.0, 1200.0],
            0.95,
        );
        assert!(
            (contra_t1 - 50.0).abs() < 0.1,
            "Contra Tier 1 with cases={cases} and 7/14 primary legs must report 50%, got {contra_t1:.2}%"
        );
    }
}

#[test]
#[ignore = "Requires external local US NTSC smb2.nes ROM"]
fn smb2_real_rom_boots_all_20_stages_and_4_characters_and_trains_cleanly() {
    let rom = smb2::resolve_rom().expect("local smb2.nes ROM available");

    // Pick one seed per character (`0..4`) so we verify Mario, Princess, Toad, and Luigi.
    let mut char_seeds = [0_u64; 4];
    for target_ch in 0..4_u8 {
        char_seeds[usize::from(target_ch)] = (1..10_000_u64)
            .find(|&s| NesSmb2CoursePattern::start_character(s) == target_ch)
            .expect("seed for character");
    }

    // Boot every single one of SMB2's 20 stages (`1-1` through `7-2`) across all 4 heroes!
    let stage_patterns: [(u8, NesSmb2CoursePattern); 20] = [
        (0, NesSmb2CoursePattern::Smb2_1_1),
        (1, NesSmb2CoursePattern::Smb2_1_2),
        (2, NesSmb2CoursePattern::Smb2_1_3),
        (3, NesSmb2CoursePattern::Smb2Desert),
        (4, NesSmb2CoursePattern::Smb2Desert),
        (5, NesSmb2CoursePattern::Smb2Desert),
        (6, NesSmb2CoursePattern::Smb2World3),
        (7, NesSmb2CoursePattern::Smb2World3),
        (8, NesSmb2CoursePattern::Smb2World3),
        (9, NesSmb2CoursePattern::Smb2Ice),
        (10, NesSmb2CoursePattern::Smb2Ice),
        (11, NesSmb2CoursePattern::Smb2Ice),
        (12, NesSmb2CoursePattern::Smb2MidGame),
        (13, NesSmb2CoursePattern::Smb2MidGame),
        (14, NesSmb2CoursePattern::Smb2MidGame),
        (15, NesSmb2CoursePattern::Smb2LateGame),
        (16, NesSmb2CoursePattern::Smb2LateGame),
        (17, NesSmb2CoursePattern::Smb2LateGame),
        (18, NesSmb2CoursePattern::Smb2LateGame),
        (19, NesSmb2CoursePattern::Smb2LateGame),
    ];

    for (idx, (level_idx, pattern)) in stage_patterns.into_iter().enumerate() {
        let target_char = (idx % 4) as u8;
        let seed = (1..100_000_u64)
            .find(|&s| {
                pattern.start_level_index(s) == level_idx
                    && NesSmb2CoursePattern::start_character(s) == target_char
            })
            .unwrap_or_else(|| panic!("seed for level {level_idx} char {target_char}"));
        let (world, rel) = NesSmb2CoursePattern::level_to_world_stage(level_idx);
        let video = if level_idx == 0 {
            VideoOutput::Enabled
        } else {
            VideoOutput::Disabled
        };
        let case = NesSmb2Case::seeded(seed, pattern, false);
        let mut ep =
            NesEpisode::new_smb2_with_rom(case, EpisodeDriver::Scripted, video, Arc::clone(&rom))
                .unwrap_or_else(|e| {
                    panic!(
                        "SMB2 {}-{} ({}) failed to boot: {e}",
                        world + 1,
                        rel + 1,
                        NesSmb2CoursePattern::character_name(target_char)
                    )
                });

        assert!(
            ep.controls_active(),
            "SMB2 {}-{} should hand over in active play",
            world + 1,
            rel + 1
        );
        let ram = ep.machine().bus().ram();
        assert_eq!(ram[0x0531], level_idx, "CurrentLevel mismatch");
        assert_eq!(ram[0x0635], world, "CurrentWorld mismatch");
        assert_eq!(ram[0x008f] & 0x03, target_char, "CurrentCharacter mismatch");
        if level_idx == 0 {
            assert!(ep.native_video_frame().is_some());
        }

        let mut obs = CreatureObservation::default();
        ep.observation_into(&mut obs).unwrap();
        let active_cells = obs.geometry.cells.iter().filter(|c| c[0] > 0.0).count();
        let hit_rays = obs.geometry.rays.iter().filter(|r| r[0] > 0.5).count();
        if target_char == 1 {
            assert!(
                obs.smb2_extras[12] > 0.5,
                "Princess must report non-zero char_float_ability (got {})",
                obs.smb2_extras[12]
            );
        } else {
            assert_eq!(
                obs.smb2_extras[12], 0.0,
                "Non-Princess character must report 0 char_float_ability"
            );
        }

        let mut last_prog = ep.progress();
        let mut peak_rays = hit_rays;
        let mut peak_cells = active_cells;
        for _ in 0..180 {
            last_prog = ep.step_headless_action(CreatureAction::Smb2(Smb2Controls::default()));
            if last_prog.outcome.is_some() {
                break;
            }
            ep.observation_into(&mut obs).unwrap();
            peak_rays = peak_rays.max(obs.geometry.rays.iter().filter(|r| r[0] > 0.5).count());
            peak_cells = peak_cells.max(obs.geometry.cells.iter().filter(|c| c[0] > 0.0).count());
        }
        assert!(
            peak_rays > 0 && peak_cells > 0,
            "SMB2 {}-{} polar sensor should see terrain during early play (peak_cells={peak_cells}, peak_rays={peak_rays})",
            world + 1,
            rel + 1
        );
        eprintln!(
            "SMB2 {}-{} ({:8}) OK: cells={peak_cells:4} rays={peak_rays:3}/128 horiz={} tick={} xng={} milli={} outcome={:?}",
            world + 1,
            rel + 1,
            NesSmb2CoursePattern::character_name(target_char),
            obs.smb2_extras[6],
            last_prog.tick,
            last_prog.crossings,
            last_prog.crossing_milli,
            last_prog.outcome,
        );
    }

    // Real-ROM transition regressions (B1/B2/B3/N5):
    // 1. Single-stage 1-1 native EndOfLevel (transient GameMode==3 cleared mid-frame) -> Exited!
    {
        let case = NesSmb2Case::seeded(1, NesSmb2CoursePattern::Smb2_1_1, false);
        let mut ep = NesEpisode::new_smb2_with_rom(
            case,
            EpisodeDriver::External,
            VideoOutput::Disabled,
            Arc::clone(&rom),
        )
        .unwrap();
        ep.machine_mut().bus_mut().ram_mut()[0x04ec] = 3; // trigger native EndOfLevel
        let mut outcome = None;
        for _ in 0..30 {
            let p = ep.step_headless_action(CreatureAction::Smb2(Smb2Controls::default()));
            if p.outcome.is_some() {
                outcome = p.outcome;
                break;
            }
        }
        assert_eq!(
            outcome,
            Some(ClockDuckOutcome::Exited),
            "B1 regression: single-stage 1-1 native EndOfLevel must return Exited"
        );
    }

    // 2. Multi-stage World 1 with 1 Bonus Chance coin (`$062B = 1`): native EndOfLevel must
    //    auto-spin & stop the Bonus Chance reels via menu_override_buttons, select the hero
    //    on Character Select, and land cleanly in active 1-2 gameplay!
    {
        let case = NesSmb2Case::seeded(1, NesSmb2CoursePattern::Smb2World1, false);
        let mut ep = NesEpisode::new_smb2_with_rom(
            case,
            EpisodeDriver::External,
            VideoOutput::Disabled,
            Arc::clone(&rom),
        )
        .unwrap();
        {
            let ram = ep.machine_mut().bus_mut().ram_mut();
            let page = usize::from(ram[0x0535]);
            ram[0x051d + page * 2] = 1; // AreaPointersByPage: exit to Level 1-2 (like boss room)
            ram[0x051e + page * 2] = 0; // Area 0, entry page 0
            ram[0x062b] = 1; // 1 SlotMachineCoin
            ram[0x04ec] = 3; // trigger native EndOfLevel -> Bonus Chance
        }
        let mut reached_1_2 = false;
        for _ in 0..900 {
            let p = ep.step_headless_action(CreatureAction::Smb2(Smb2Controls::default()));
            assert_eq!(
                p.outcome, None,
                "World 1 post-clear Bonus Chance transition must not terminate prematurely"
            );
            if ep.controls_active() && ep.machine().bus().ram()[0x0531] == 1 {
                reached_1_2 = true;
                break;
            }
        }
        assert!(
            reached_1_2,
            "B3 regression: World 1 with 1 Bonus Chance coin must advance through Bonus Chance + Character Select into active 1-2 (got level={} coins={} active={})",
            ep.machine().bus().ram()[0x0531],
            ep.machine().bus().ram()[0x062b],
            ep.controls_active(),
        );
    }

    // 3. Real-ROM Warp (`GameMode = 4` -> native DoWorldWarp): must terminate as TimedOut!
    {
        let case = NesSmb2Case::seeded(1, NesSmb2CoursePattern::Smb2World1, false);
        let mut ep = NesEpisode::new_smb2_with_rom(
            case,
            EpisodeDriver::External,
            VideoOutput::Disabled,
            Arc::clone(&rom),
        )
        .unwrap();
        ep.machine_mut().bus_mut().ram_mut()[0x04ec] = 4; // trigger native DoWorldWarp
        let mut outcome = None;
        for _ in 0..30 {
            let p = ep.step_headless_action(CreatureAction::Smb2(Smb2Controls::default()));
            if p.outcome.is_some() {
                outcome = p.outcome;
                break;
            }
        }
        assert_eq!(
            outcome,
            Some(ClockDuckOutcome::TimedOut),
            "B2 regression: native DoWorldWarp must terminate immediately as TimedOut"
        );
    }

    // 4. `tick_sample().goal` matches `encode_ram_into`'s dynamic boss goal (N5).
    {
        let case = NesSmb2Case::seeded(1, NesSmb2CoursePattern::Smb2_1_1, false);
        let mut ep = NesEpisode::new_smb2_with_rom(
            case,
            EpisodeDriver::External,
            VideoOutput::Disabled,
            Arc::clone(&rom),
        )
        .unwrap();
        {
            let ram = ep.machine_mut().bus_mut().ram_mut();
            let px = ram[0x0428];
            let py = ram[0x042b];
            let cx = (i32::from(ram[0x04be]) << 8) | i32::from(ram[0x04c0]);
            let cy = (i32::from(ram[0x00ca] as i8) << 8) | i32::from(ram[0x00cb]);
            let bx = cx + i32::from(px.saturating_sub(48));
            let by = cy + i32::from(py);
            ram[0x0051] = 1; // slot 0 alive
            ram[0x0090] = 0x1c; // Birdo to the left of player
            ram[0x0015] = ((bx >> 8) & 0xff) as u8;
            ram[0x0029] = (bx & 0xff) as u8;
            ram[0x001f] = ((by >> 8) & 0xff) as u8;
            ram[0x0033] = (by & 0xff) as u8;
        }
        let mut obs = CreatureObservation::default();
        ep.observation_into(&mut obs).unwrap();
        let sample = ep.tick_sample().unwrap();
        assert!(
            obs.self_goal[0] < 0.0 && (sample.goal.x - sample.position.x) < 0.0,
            "N5 regression: tick_sample goal ({:?}) must match dynamic observation goal X ({})",
            sample.goal - sample.position,
            obs.self_goal[0]
        );
    }

    // End-to-end 2-generation Trainer + resume smoke check with smb2_controls_v1.
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = TrainerConfig::nes_smb2(None);
    cfg.population = 4;
    cfg.islands = 2;
    cfg.cases_per_generation = 1;
    cfg.generations = 2;
    cfg.workers = 2;
    let mut trainer = Trainer::new(cfg, dir.path().to_path_buf()).unwrap();
    let g1 = trainer.run_generation().unwrap();
    assert_eq!(g1.summary().generation, 1);
    assert!(g1.summary().config.rom_identity.is_some());
    assert_eq!(g1.best.case.task(), CreatureTask::NesSmb2);
    g1.best.validate_replay().unwrap();
    drop(trainer);

    let mut resumed = Trainer::resume(dir.path().to_path_buf()).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.summary().generation, 2);
    g2.best.validate_replay().unwrap();
    eprintln!(
        "SMB2 Trainer smoke OK: gen1={:?} gen2={:?} rom_id={:?}",
        g1.summary().best_terms,
        g2.summary().best_terms,
        g2.summary().config.rom_identity
    );
}

#[test]
fn bubble_bobble_controls_case_serde_and_curriculum_sampling_cover_all_113_rounds_and_coop_mix() {
    use engine_common::{
        NesBubbleBobbleCoursePattern,
        brain_controls::{BodyProfile, BubbleBobbleControls},
    };
    use engine_nes::ControllerButtons;
    use std::collections::BTreeSet;

    // 1. Lossless 3-channel button mapping: deadzone ±250, never sets Up/Down/Select/Start.
    let neutral = bubble_bobble::controls_to_nes_buttons(BubbleBobbleControls::default());
    assert_eq!(neutral, ControllerButtons::NONE);
    let deadzone = bubble_bobble::controls_to_nes_buttons(BubbleBobbleControls {
        move_x_milli: 250,
        jump: false,
        bubble: false,
    });
    assert_eq!(deadzone, ControllerButtons::NONE);
    let right_jump_blow = bubble_bobble::controls_to_nes_buttons(BubbleBobbleControls {
        move_x_milli: 251,
        jump: true,
        bubble: true,
    });
    assert!(right_jump_blow.contains(ControllerButtons::RIGHT));
    assert!(right_jump_blow.contains(ControllerButtons::A));
    assert!(right_jump_blow.contains(ControllerButtons::B));
    assert!(!right_jump_blow.contains(ControllerButtons::LEFT));
    assert!(!right_jump_blow.contains(ControllerButtons::UP));
    assert!(!right_jump_blow.contains(ControllerButtons::DOWN));
    let left_only = bubble_bobble::controls_to_nes_buttons(BubbleBobbleControls {
        move_x_milli: -251,
        jump: false,
        bubble: false,
    });
    assert_eq!(left_only, ControllerButtons::LEFT);

    // 2. Body profile decode round-trip.
    let body = BodyProfile::nes_bubble_bobble();
    assert_eq!(body.action_width(), 3);
    let dec = BubbleBobbleControls::decode(&[-0.8, 0.4, 0.9], &body);
    assert!(!dec.invalid);
    assert_eq!(dec.controls.move_x_milli, -800);
    assert!(dec.controls.jump);
    assert!(dec.controls.bubble);

    // 3. All 10 tiers cover rounds 1..=112 plus Super Drunk (113).
    assert_eq!(NesBubbleBobbleCoursePattern::CURRICULUM.len(), 10);
    let mut covered_rounds = BTreeSet::new();
    for (idx, &pat) in NesBubbleBobbleCoursePattern::CURRICULUM.iter().enumerate() {
        assert_eq!(pat.tier(), idx as u8);
        assert_eq!(
            NesBubbleBobbleCoursePattern::parse_slug(pat.slug()),
            Some(pat)
        );
        let mut seen_1p = 0_usize;
        let mut seen_2p = 0_usize;
        for seed in 1..=400_u64 {
            let r = pat.start_round(seed);
            assert!((1..=113).contains(&r), "round {r} out of range for {pat:?}");
            covered_rounds.insert(r);
            if pat.start_two_player(seed) {
                seen_2p += 1;
            } else {
                seen_1p += 1;
            }
        }
        if matches!(
            pat,
            NesBubbleBobbleCoursePattern::BbSuperDrunk | NesBubbleBobbleCoursePattern::BbFullRun
        ) {
            assert_eq!(seen_1p, 0, "{pat:?} must always run 2P co-op");
            assert_eq!(seen_2p, 400);
        } else {
            assert!(
                seen_1p > 120 && seen_2p > 120,
                "{pat:?} should mix 1P and 2P ~50/50 (got 1P={seen_1p}, 2P={seen_2p})"
            );
        }
    }
    // Note: BbRounds75To99 samples 75..=98 (2-round chain covers 99 as second stage);
    // verify all starting rounds 1..=98, 100..=111, and 113 are directly sampled.
    for r in 1..=98_u8 {
        assert!(covered_rounds.contains(&r), "missing starting round {r}");
    }
    for r in 100..=111_u8 {
        assert!(
            covered_rounds.contains(&r),
            "missing secret starting round {r}"
        );
    }
    assert!(covered_rounds.contains(&113), "missing Super Drunk (113)");

    // 4. Case serde round-trip.
    let case = NesBubbleBobbleCase::seeded(99, NesBubbleBobbleCoursePattern::BbSecretRounds, true);
    let json = serde_json::to_string(&case).unwrap();
    let back: NesBubbleBobbleCase = serde_json::from_str(&json).unwrap();
    assert_eq!(back, case);
}

#[test]
fn bubble_bobble_tile_solidness_airflow_and_24x32_polar_grid() {
    use engine_common::{NesBubbleBobbleCoursePattern, brain_controls::BubbleBobbleControls};

    // Only tile == 0 is solid; tile == 7 is visual-only pass-through!
    assert!(bubble_bobble::is_tile_solid(0));
    for t in [1_u8, 2, 3, 4, 7, 9, 10, 11, 12] {
        assert!(
            !bubble_bobble::is_tile_solid(t),
            "tile {t} must be pass-through"
        );
    }

    // Airflow encoding matches $DBC0..$DC30.
    assert_eq!(bubble_bobble::tile_airflow_dir(3), (1.0, 0.0));
    assert_eq!(bubble_bobble::tile_airflow_dir(11), (1.0, 0.0)); // 3 | 8
    assert_eq!(bubble_bobble::tile_airflow_dir(4), (-1.0, 0.0));
    assert_eq!(bubble_bobble::tile_airflow_dir(12), (-1.0, 0.0)); // 4 | 8
    assert_eq!(bubble_bobble::tile_airflow_dir(2), (0.0, -1.0));
    assert_eq!(bubble_bobble::tile_airflow_dir(7), (0.0, -1.0));
    assert_eq!(bubble_bobble::tile_airflow_dir(1), (0.0, 1.0));

    // Build a 24x32 room in RAM ($0500..$07FF): open interior (tile=3 airflow right),
    // solid walls/floor (tile=0), plus a tile=7 decorative brick right next to Bub.
    let mut ram = [0_u8; 2048];
    ram[0x0500..0x0800].fill(3); // open with rightward airflow
    for c in 0..32 {
        ram[0x0500 + c] = 0; // ceiling row 0
        ram[0x0500 + 23 * 32 + c] = 0; // floor row 23
    }
    for r in 0..24 {
        ram[0x0500 + r * 32] = 0;
        ram[0x0500 + r * 32 + 1] = 0;
        ram[0x0500 + r * 32 + 30] = 0;
        ram[0x0500 + r * 32 + 31] = 0;
    }
    // Decorative pass-through brick at row 20, col 10 (should NOT block rays!).
    ram[0x0500 + 20 * 32 + 10] = 7;

    ram[0x0012] = 1; // players active
    ram[0x002e] = 3; // P1 lives
    ram[0x0200] = 192; // P1 OAM Y (standing on row 23 floor)
    ram[0x0203] = 64; // P1 OAM X (col 8)

    let adapter = BubbleBobbleAdapter::new(NesBubbleBobbleCoursePattern::BbRound1, 1);
    let mut obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 0, 5, BubbleBobbleControls::default(), &mut obs)
        .unwrap();

    let solid_cells = obs.geometry.cells.iter().filter(|c| c[0] > 0.0).count();
    let ray_hits = obs.geometry.rays.iter().filter(|r| r[0] > 0.5).count();
    assert!(solid_cells > 0, "polar cells should see walls/floor");
    assert!(
        ray_hits > 64,
        "closed room should hit rays all around (got {ray_hits})"
    );
    // Airflow at Bub's tile is tile=3 -> (+1.0, 0.0).
    assert!(
        (obs.bb_extras[7] - 1.0).abs() < 1e-4,
        "expected airflow_x=+1"
    );
    assert!(obs.bb_extras[8].abs() < 1e-4, "expected airflow_y=0");
}

#[test]
fn bubble_bobble_ram_encoding_handles_p1_p2_partner_enemies_bubbles_baron_and_super_drunk() {
    use engine_common::{NesBubbleBobbleCoursePattern, brain_controls::BubbleBobbleControls};

    let mut ram = [0_u8; 2048];
    ram[0x0500..0x0800].fill(1); // open interior (airflow up)
    ram[0x0012] = 1;
    ram[0x0013] = 1;
    ram[0x0014] = 1;

    // P1 Bub at (48, 180) and P2 Bob at (192, 140), both alive.
    ram[0x002e] = 3;
    ram[0x0030] = 0x81 | 0x04; // speed + rapid
    ram[0x0036] = 10; // bubble cooldown
    ram[0x0200] = 180;
    ram[0x0203] = 48;

    ram[0x0042] = 3;
    ram[0x0044] = 0x08; // fire bubbles
    ram[0x0208] = 140;
    ram[0x020b] = 192;

    // Enemy 0: free Zen-Chan (species 1) at (120, 180).
    ram[0x0068] = 1;
    ram[0x006a] = 0x00;
    ram[0x0210] = 180;
    ram[0x0213] = 120;

    // Enemy 1: trapped Mighta (species 5) at (160, 120).
    ram[0x006c] = 5;
    ram[0x006e] = 0x10; // ENEMY_FLAG_TRAPPED
    ram[0x0218] = 120;
    ram[0x021b] = 160;

    // Floating bubble in slot 0 at (80, 160), fruit in slot 1 at (96, 180).
    ram[0x0088] = 1;
    ram[0x0288] = 160;
    ram[0x028b] = 80;
    ram[0x008c] = 0xff; // fruit
    ram[0x0290] = 180;
    ram[0x0293] = 96;

    // Baron von Blubba active ($C4 == 4) at (200, 64).
    ram[0x00c4] = 4;
    ram[0x0258] = 64;
    ram[0x025b] = 200;

    let adapter = BubbleBobbleAdapter::new(NesBubbleBobbleCoursePattern::BbFullRun, 1);
    let mut p1_obs = CreatureObservation::default();
    let mut p2_obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 0, 10, BubbleBobbleControls::default(), &mut p1_obs)
        .unwrap();
    adapter
        .encode_ram_into(&ram, 1, 10, BubbleBobbleControls::default(), &mut p2_obs)
        .unwrap();

    // P1 sees speed+rapid (`[4]`, `[5]`); P2 sees fire breath (`[6]`).
    assert_eq!(p1_obs.bb_extras[4], 1.0);
    assert_eq!(p1_obs.bb_extras[5], 1.0);
    assert_eq!(p1_obs.bb_extras[6], 0.0);
    assert_eq!(p2_obs.bb_extras[6], 1.0);

    // Partner relative coordinates are opposite signs for P1 vs P2!
    assert_eq!(p1_obs.bb_extras[14], 1.0);
    assert_eq!(p2_obs.bb_extras[14], 1.0);
    assert!(p1_obs.bb_extras[15] > 0.2, "Bob is to the right of Bub");
    assert!(p2_obs.bb_extras[15] < -0.2, "Bub is to the left of Bob");
    assert!(
        p1_obs.bb_extras[16] > 0.0,
        "Bob is higher (world Y+) than Bub"
    );
    assert!(
        p2_obs.bb_extras[16] < 0.0,
        "Bub is lower (world Y-) than Bob"
    );

    // Hurry pressure maxed when Baron von Blubba is active.
    assert_eq!(p1_obs.bb_extras[11], 1.0);
    assert_eq!(p1_obs.bb_extras[13], 0.0); // normal stage, not Super Drunk

    // Verify objects populated (free enemy, trapped enemy, bubble, fruit, Baron, partner).
    let active_objects = p1_obs.objects.iter().filter(|o| o[0] > 0.5).count();
    assert!(
        active_objects >= 5,
        "expected >=5 polar objects, got {active_objects}"
    );

    // Now test Super Drunk arena encoding ($0462 != 0).
    ram[0x0462] = 1;
    ram[0x006f] = 30; // 50% HP
    ram[0x006d] = 0; // active boss phase
    ram[0x006b] = 0x03; // 2 flying bottles
    ram[0x0230] = 100; // boss center Y
    ram[0x0233] = 128; // boss center X
    ram[0x0258] = 120; // bottle 0
    ram[0x025b] = 90;
    ram[0x0260] = 130; // bottle 1
    ram[0x0263] = 150;
    ram[0x0465] = 1; // left Lightning Potion available
    ram[0x0466] = 1; // right Lightning Potion available
    let mut boss_obs = CreatureObservation::default();
    adapter
        .encode_ram_into(&ram, 0, 10, BubbleBobbleControls::default(), &mut boss_obs)
        .unwrap();
    assert_eq!(boss_obs.bb_extras[13], 1.0, "boss_active must be 1.0");
    assert!(
        (boss_obs.bb_extras[10] - 0.5).abs() < 0.05,
        "boss HP fraction should be ~0.5, got {}",
        boss_obs.bb_extras[10]
    );
    assert_eq!(
        boss_obs.bb_extras[12], 1.0,
        "goal_is_pop_or_pickup should be 1.0 when Lightning Potion is target"
    );
}

#[test]
fn bubble_bobble_progress_prevents_trap_farming_enforces_one_life_and_disallows_warps() {
    use engine_common::NesBubbleBobbleCoursePattern;

    // 1. Anti-trap-farming + kill progress + 1-life P2 death.
    let mut ram = [0_u8; 2048];
    ram[0x0500..0x0800].fill(1);
    ram[0x0012] = 1;
    ram[0x0013] = 1;
    ram[0x0014] = 1;
    ram[0x0401] = 0; // Round 1 (0-based)
    ram[0x002e] = 3; // P1 lives
    ram[0x0042] = 3; // P2 lives
    ram[0x0200] = 180;
    ram[0x0203] = 48;
    ram[0x0208] = 180;
    ram[0x020b] = 200;
    // 2 enemies in slots 0 and 1.
    ram[0x0068] = 1;
    ram[0x0210] = 180;
    ram[0x0213] = 120;
    ram[0x006c] = 1;
    ram[0x0218] = 180;
    ram[0x021b] = 150;

    let mut adapter = BubbleBobbleAdapter::new(NesBubbleBobbleCoursePattern::BbFullRun, 1);
    adapter.reset_from_ram_for_test(&ram);

    let p0 = adapter.update_from_ram_for_test(&ram, 1);
    assert_eq!(p0.outcome, None);

    // Trap enemy 0 -> points increase.
    ram[0x006a] = 0x10;
    let p_trap1 = adapter.update_from_ram_for_test(&ram, 2);
    assert!(
        p_trap1.cleared > p0.cleared,
        "first trap must award progress"
    );

    // Enemy 0 breaks free and gets re-trapped -> MUST NOT farm additional points!
    ram[0x006a] = 0x00;
    let _ = adapter.update_from_ram_for_test(&ram, 3);
    ram[0x006a] = 0x10;
    let p_retrap = adapter.update_from_ram_for_test(&ram, 4);
    assert_eq!(
        p_retrap.crossings, p_trap1.crossings,
        "re-trapping same enemy must not farm crossings"
    );
    assert_eq!(
        p_retrap.crossing_milli, p_trap1.crossing_milli,
        "re-trapping same enemy must not farm points"
    );

    // Kill enemy 0 -> points jump further.
    ram[0x006a] = 0x08;
    let p_kill = adapter.update_from_ram_for_test(&ram, 5);
    assert!(
        p_kill.crossings > p_trap1.crossings || p_kill.crossing_milli > p_trap1.crossing_milli,
        "killing enemy must advance progress"
    );

    // P2 dies (lives drop 3 -> 2) -> immediate Fell (one-life rule on either seat!).
    ram[0x0042] = 2;
    let p_p2_dead = adapter.update_from_ram_for_test(&ram, 6);
    assert_eq!(
        p_p2_dead.outcome,
        Some(ClockDuckOutcome::Fell),
        "P2 death must end 2P co-op episode immediately as Fell"
    );

    // 2. Warp Umbrella ($044D != 0) -> immediate TimedOut.
    let mut warp_ram = ram;
    warp_ram[0x0042] = 3;
    let mut warp_adapter = BubbleBobbleAdapter::new(NesBubbleBobbleCoursePattern::BbFullRun, 1);
    warp_adapter.reset_from_ram_for_test(&warp_ram);
    warp_ram[0x044d] = 3; // Orange/Red/Purple Warp Umbrella active
    let p_warp = warp_adapter.update_from_ram_for_test(&warp_ram, 2);
    assert_eq!(
        p_warp.outcome,
        Some(ClockDuckOutcome::TimedOut),
        "Warp Umbrella skip must terminate immediately as TimedOut"
    );

    // 3. Potion Bonus Room ($045F != 0) -> immediate TimedOut.
    let mut bonus_ram = ram;
    bonus_ram[0x0042] = 3;
    let mut bonus_adapter = BubbleBobbleAdapter::new(NesBubbleBobbleCoursePattern::BbFullRun, 1);
    bonus_adapter.reset_from_ram_for_test(&bonus_ram);
    bonus_ram[0x045f] = 1;
    let p_bonus = bonus_adapter.update_from_ram_for_test(&bonus_ram, 2);
    assert_eq!(
        p_bonus.outcome,
        Some(ClockDuckOutcome::TimedOut),
        "Potion enemy-skip bonus room must terminate immediately as TimedOut"
    );

    // 4. Super Drunk boss progress: Lightning Potion -> damage -> giant bubble -> victory (Exited!).
    let mut boss_ram = [0_u8; 2048];
    boss_ram[0x0500..0x0800].fill(1);
    boss_ram[0x0012] = 1;
    boss_ram[0x0013] = 1;
    boss_ram[0x0014] = 1;
    boss_ram[0x0401] = 0x70;
    boss_ram[0x0462] = 1;
    boss_ram[0x002e] = 3;
    boss_ram[0x0042] = 3;
    boss_ram[0x006f] = 60;
    boss_ram[0x006d] = 0;
    boss_ram[0x0072] = 0;
    boss_ram[0x0200] = 180;
    boss_ram[0x0203] = 48;
    boss_ram[0x0208] = 180;
    boss_ram[0x020b] = 200;
    boss_ram[0x0230] = 100;
    boss_ram[0x0233] = 128;

    let mut boss_adapter = BubbleBobbleAdapter::new(NesBubbleBobbleCoursePattern::BbSuperDrunk, 1);
    boss_adapter.reset_from_ram_for_test(&boss_ram);
    let b0 = boss_adapter.update_from_ram_for_test(&boss_ram, 1);
    assert_eq!(b0.outcome, None);

    // Pick up Lightning Potion (0x40 power-up bit on P1).
    boss_ram[0x0030] = 0x40;
    let b_pot = boss_adapter.update_from_ram_for_test(&boss_ram, 2);
    assert!(
        b_pot.cleared > b0.cleared,
        "Lightning Potion must award progress"
    );

    // Deal half HP damage.
    boss_ram[0x006f] = 30;
    let b_dmg = boss_adapter.update_from_ram_for_test(&boss_ram, 3);
    assert!(b_dmg.crossings >= 1, "50% boss damage must cross milestone");

    // Giant bubble phase ($6D == 2).
    boss_ram[0x006f] = 0;
    boss_ram[0x006d] = 2;
    let b_giant = boss_adapter.update_from_ram_for_test(&boss_ram, 4);
    assert!(
        b_giant.crossings >= 3,
        "giant bubble phase must advance near clear"
    );

    // Pop Super Drunk ($72 != 0) -> Exited!
    boss_ram[0x0072] = 1;
    let b_win = boss_adapter.update_from_ram_for_test(&boss_ram, 5);
    assert_eq!(b_win.outcome, Some(ClockDuckOutcome::Exited));
    assert_eq!(b_win.crossings, 4);
}

#[test]
fn bubble_bobble_rom_detection_and_identity_verification_work() {
    let mut valid = vec![0_u8; 16 + 131_072 + 32_768];
    valid[0..4].copy_from_slice(b"NES\x1a");
    valid[4] = 8; // 128 KiB PRG
    valid[5] = 4; // 32 KiB CHR
    valid[6] = 0x10; // Mapper 1 (MMC1)
    valid[16 + 0x1fffa..16 + 0x20000].copy_from_slice(&[0x07, 0xce, 0x82, 0xe8, 0x61, 0xce]);
    let img = engine_nes::CartridgeImage::parse(&valid).unwrap();
    assert!(bubble_bobble::is_bubble_bobble_cartridge(&img, None));

    let id = bubble_bobble::format_rom_identity(img.identity());
    assert!(bubble_bobble::verify_rom_identity(&img, &id).is_ok());
    assert!(bubble_bobble::verify_rom_identity(&img, "163856:0000000000000000").is_err());

    // Wrong vectors rejected.
    let mut bad_vec = valid.clone();
    bad_vec[16 + 0x1fffa] = 0x00;
    let bad_img = engine_nes::CartridgeImage::parse(&bad_vec).unwrap();
    assert!(!bubble_bobble::is_bubble_bobble_cartridge(&bad_img, None));

    // Wrong mapper rejected.
    let mut bad_mapper = valid;
    bad_mapper[6] = 0x40;
    let bad_mapper_img = engine_nes::CartridgeImage::parse(&bad_mapper).unwrap();
    assert!(!bubble_bobble::is_bubble_bobble_cartridge(
        &bad_mapper_img,
        None
    ));
}

#[test]
fn bubble_bobble_progress_percent_accounts_for_10_tiers_and_review_slots() {
    use crate::remote::catalog::{continuous_progress_percent_from_terms, expected_legs_per_visit};
    use engine_common::{CoursePattern, CreatureTask, NesBubbleBobbleCoursePattern};

    // Single-stage T0 = 4 legs; 2-stage T2 = 8 legs; 10-stage T8 = 40 legs; 100-stage T9 = 400 legs.
    assert_eq!(
        expected_legs_per_visit(
            CreatureTask::NesBubbleBobble,
            Some(0),
            &[CoursePattern::NesBubbleBobble(
                NesBubbleBobbleCoursePattern::BbRound1
            )],
            false,
        ),
        4.0
    );
    assert_eq!(
        expected_legs_per_visit(
            CreatureTask::NesBubbleBobble,
            Some(8),
            &[CoursePattern::NesBubbleBobble(
                NesBubbleBobbleCoursePattern::BbGauntlet10
            )],
            false,
        ),
        40.0
    );
    assert_eq!(
        expected_legs_per_visit(
            CreatureTask::NesBubbleBobble,
            Some(9),
            &[CoursePattern::NesBubbleBobble(
                NesBubbleBobbleCoursePattern::BbFullRun
            )],
            false,
        ),
        400.0
    );

    // T0 (single-stage R1, configured 8 -> capped 2 primary slots * 4 legs):
    // 1 exit + 1 non-exit at half progress (2 legs) -> 75%.
    let pct = continuous_progress_percent_from_terms(
        CreatureTask::NesBubbleBobble,
        8,
        Some(0),
        &[CoursePattern::NesBubbleBobble(
            NesBubbleBobbleCoursePattern::BbRound1,
        )],
        true,
        [1.0, 2.0, 0.0, 0.0, 0.0, 0.0],
        0.95,
    );
    assert!((pct - 75.0).abs() < 0.1, "expected 75%, got {pct}");

    // T2 (multi-room R10-24, configured 6 -> 4 primary 2-round slots * 8 legs):
    // 2 exits + 2 non-exits at half progress (8 legs total) -> 75%.
    let t2_pct = continuous_progress_percent_from_terms(
        CreatureTask::NesBubbleBobble,
        6,
        Some(2),
        &[CoursePattern::NesBubbleBobble(
            NesBubbleBobbleCoursePattern::BbRounds10To24,
        )],
        true,
        [2.0, 8.0, 0.0, 0.0, 0.0, 0.0],
        0.95,
    );
    assert!((t2_pct - 75.0).abs() < 0.1, "expected 75%, got {t2_pct}");
}

#[test]
#[ignore = "Requires external local US NTSC Bubble Bobble.nes ROM"]
fn bubble_bobble_real_rom_boots_all_113_rounds_1p_and_2p_and_trains_cleanly() {
    use engine_common::{NesBubbleBobbleCoursePattern, brain_controls::BubbleBobbleControls};

    let rom = bubble_bobble::resolve_rom().expect("local Bubble Bobble.nes ROM available");

    // 1. Boot every single one of Bubble Bobble's 113 rounds (1..=112 + Super Drunk 113),
    //    alternating 1P and 2P on rounds 1..=112 and testing 2P on Super Drunk (113)!
    for round in 1..=113_u8 {
        let two_player = round == 113 || (round % 2 == 0);
        let pattern = if round == 1 {
            NesBubbleBobbleCoursePattern::BbRound1
        } else if round <= 9 {
            NesBubbleBobbleCoursePattern::BbEarly
        } else if round <= 24 {
            NesBubbleBobbleCoursePattern::BbRounds10To24
        } else if round <= 48 {
            NesBubbleBobbleCoursePattern::BbRounds25To48
        } else if round <= 74 {
            NesBubbleBobbleCoursePattern::BbRounds49To74
        } else if round <= 99 {
            NesBubbleBobbleCoursePattern::BbRounds75To99
        } else if round <= 112 {
            NesBubbleBobbleCoursePattern::BbSecretRounds
        } else {
            NesBubbleBobbleCoursePattern::BbSuperDrunk
        };
        let mut machine = engine_nes::NesMachine::power_on(
            (*rom).clone(),
            engine_nes::MachineConfig {
                video: if round == 1 || round == 113 {
                    VideoOutput::Enabled
                } else {
                    VideoOutput::Disabled
                },
                audio: engine_nes::AudioOutput::Disabled,
                ..engine_nes::MachineConfig::default()
            },
        );
        let adapter = BubbleBobbleAdapter::new_for_round_test(pattern, round, two_player);
        adapter
            .boot_round_for_test(&mut machine, round, two_player)
            .unwrap_or_else(|e| {
                panic!(
                    "Bubble Bobble round {round} ({}) failed to boot: {e}",
                    if two_player { "2P" } else { "1P" }
                )
            });

        let ram = machine.bus().ram();
        assert_eq!(ram[0x0012], 1, "round {round}: player task must be active");
        assert!(ram[0x002e] >= 3, "round {round}: P1 lives must be >= 3");
        if two_player {
            assert!(ram[0x0042] >= 3, "round {round}: P2 lives must be >= 3");
        } else {
            assert_eq!(ram[0x0042], 0, "round {round}: P2 must be inactive in 1P");
        }
        if round == 113 {
            assert_ne!(ram[0x0462], 0, "round 113 must set Super Drunk boss flag");
            assert!(ram[0x006f] > 0, "Super Drunk must start with HP > 0");
        } else {
            assert_eq!(
                ram[0x0462], 0,
                "normal round {round} must not set boss flag"
            );
            assert_eq!(ram[0x0401], round, "round {round} loaded wrong $0401 index");
        }

        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(ram, 0, 0, BubbleBobbleControls::default(), &mut obs)
            .unwrap();
        let solid_cells = obs.geometry.cells.iter().filter(|c| c[0] > 0.0).count();
        let ray_hits = obs.geometry.rays.iter().filter(|r| r[0] > 0.5).count();
        assert!(
            solid_cells > 0 && ray_hits > 0,
            "round {round}: polar sensor should see arena terrain (cells={solid_cells}, rays={ray_hits})"
        );
        if round <= 3 || round == 50 || round == 99 || round == 100 || round == 112 || round == 113
        {
            eprintln!(
                "Bubble Bobble R{round:3} ({}) OK: $0401={:#04x} $0462={} cells={solid_cells:4} rays={ray_hits:3}/128 p1=({},{}) p2=({},{})",
                if two_player { "2P" } else { "1P" },
                ram[0x0401],
                ram[0x0462],
                ram[0x0203],
                ram[0x0200],
                ram[0x020b],
                ram[0x0208],
            );
        }
    }

    // 2. Verify simultaneous 2P co-op movement + bubble blowing + Phase A/B distinct timing + live parity!
    {
        let seed_2p = (1..10_000_u64)
            .find(|&s| NesBubbleBobbleCoursePattern::BbRound1.start_two_player(s))
            .expect("2P seed");
        let case_a =
            NesBubbleBobbleCase::seeded(seed_2p, NesBubbleBobbleCoursePattern::BbRound1, false);
        let case_b =
            NesBubbleBobbleCase::seeded(seed_2p, NesBubbleBobbleCoursePattern::BbRound1, true);
        let mut ep = NesEpisode::new_bubble_bobble_with_rom(
            case_a,
            EpisodeDriver::External,
            VideoOutput::Enabled,
            Arc::clone(&rom),
        )
        .unwrap();
        let ep_b = NesEpisode::new_bubble_bobble_with_rom(
            case_b,
            EpisodeDriver::External,
            VideoOutput::Disabled,
            Arc::clone(&rom),
        )
        .unwrap();
        assert_ne!(
            ep.machine().bus().ram()[0x001f],
            ep_b.machine().bus().ram()[0x001f],
            "Phase A and Phase B must boot on distinct frame-counter/PRNG phases"
        );
        assert!(ep.supports_second_seat());
        assert!(ep.native_video_frame().is_some());

        // Verify live adapter synced via sync_live_stage_from_ram matches training observation!
        let mut live_adapter = BubbleBobbleAdapter::new_live(true);
        live_adapter.update_live_velocities(ep.machine().bus().ram());
        live_adapter.sync_live_stage_from_ram(ep.machine().bus().ram());
        let mut train_obs = CreatureObservation::default();
        let mut live_obs = CreatureObservation::default();
        ep.observation_into(&mut train_obs).unwrap();
        live_adapter
            .encode_ram_into(
                ep.machine().bus().ram(),
                0,
                0,
                BubbleBobbleControls::default(),
                &mut live_obs,
            )
            .unwrap();
        assert_eq!(
            train_obs.bb_extras, live_obs.bb_extras,
            "B4 regression: live adapter extras must match training extras on real ROM"
        );

        let start_p1_x = ep.machine().bus().ram()[0x0203];
        let start_p2_x = ep.machine().bus().ram()[0x020b];
        for tick in 0..45_u64 {
            let p1 = BubbleBobbleControls {
                move_x_milli: 1000,
                jump: false,
                bubble: tick == 10,
            };
            let p2 = BubbleBobbleControls {
                move_x_milli: -1000,
                jump: false,
                bubble: tick == 10,
            };
            let p = ep.step_action_pair(
                CreatureAction::BubbleBobble(p1),
                CreatureAction::BubbleBobble(p2),
            );
            assert_eq!(p.outcome, None);
        }
        let end_p1_x = ep.machine().bus().ram()[0x0203];
        let end_p2_x = ep.machine().bus().ram()[0x020b];
        assert!(
            end_p1_x > start_p1_x + 10,
            "P1 Bub should move right (start={start_p1_x}, end={end_p1_x})"
        );
        assert!(
            end_p2_x + 10 < start_p2_x,
            "P2 Bob should move left (start={start_p2_x}, end={end_p2_x})"
        );
        let mut obs1 = CreatureObservation::default();
        let mut obs2 = CreatureObservation::default();
        ep.observation_into(&mut obs1).unwrap();
        ep.partner_observation_into(&mut obs2).unwrap();
        assert_eq!(obs1.bb_extras[14], 1.0);
        assert_eq!(obs2.bb_extras[14], 1.0);
        assert!(obs1.bb_extras[15] * obs2.bb_extras[15] <= 0.0);
        eprintln!(
            "Bubble Bobble 2P co-op simultaneous control + Phase A/B + live parity OK: P1 {start_p1_x}->{end_p1_x}, P2 {start_p2_x}->{end_p2_x}"
        );
    }

    // 2b. B1 regression: measure actual Round 1 -> Round 2 transition cost on real ROM and confirm
    //     BbFullRun's 180,000-tick budget gives >2.5x headroom over 99 mandatory transitions.
    {
        let case = NesBubbleBobbleCase::seeded(1, NesBubbleBobbleCoursePattern::BbFullRun, false);
        let mut ep = NesEpisode::new_bubble_bobble_with_rom(
            case,
            EpisodeDriver::External,
            VideoOutput::Disabled,
            Arc::clone(&rom),
        )
        .unwrap();
        // Mark all Round 1 enemies popped on tick 0 to measure pure ROM clear+scroll transition cost.
        {
            let ram = ep.machine_mut().bus_mut().ram_mut();
            for i in 0..7 {
                let zp = 0x0068 + i * 4;
                if (ram[zp] & 0x0f) != 0 {
                    ram[zp + 2] |= 0x08;
                }
            }
        }
        let mut r2_tick = None;
        for _ in 0..1_200 {
            let p = ep.step_headless_action_pair(
                CreatureAction::BubbleBobble(BubbleBobbleControls::default()),
                CreatureAction::BubbleBobble(BubbleBobbleControls::default()),
            );
            assert_eq!(p.outcome, None);
            let ram = ep.machine().bus().ram();
            if bubble_bobble::is_ram_gameplay_active(ram) && ram[0x0401] == 2 {
                r2_tick = Some(p.tick);
                break;
            }
        }
        let transition_ticks = r2_tick.expect("Round 1 instant clear must reach Round 2");
        let min_full_run_transitions = transition_ticks * 99;
        assert!(
            min_full_run_transitions * 2 < NesBubbleBobbleCoursePattern::BbFullRun.visit_ticks(),
            "B1 regression: 99 transitions ({min_full_run_transitions} ticks) must fit well inside Full Run budget ({})",
            NesBubbleBobbleCoursePattern::BbFullRun.visit_ticks()
        );
        eprintln!(
            "Bubble Bobble B1 transition budget OK: 1 transition={transition_ticks} ticks, 99x={min_full_run_transitions} vs budget {}",
            NesBubbleBobbleCoursePattern::BbFullRun.visit_ticks()
        );
    }

    // 2c. B3 real-ROM regression: Super Drunk intro ($006D == 0x0F) must NOT award giant-bubble milestone.
    {
        let case =
            NesBubbleBobbleCase::seeded(1, NesBubbleBobbleCoursePattern::BbSuperDrunk, false);
        let mut ep = NesEpisode::new_bubble_bobble_with_rom(
            case,
            EpisodeDriver::External,
            VideoOutput::Disabled,
            Arc::clone(&rom),
        )
        .unwrap();
        let mut obs = CreatureObservation::default();
        ep.observation_into(&mut obs).unwrap();
        assert_eq!(
            obs.bb_extras[9], 0.0,
            "Super Drunk must not appear bubbled at start"
        );
        let p = ep.step_headless_action_pair(
            CreatureAction::BubbleBobble(BubbleBobbleControls::default()),
            CreatureAction::BubbleBobble(BubbleBobbleControls::default()),
        );
        assert!(
            p.crossings == 0 && p.crossing_milli < 250,
            "B3 regression: idle Super Drunk tick 1 must not receive giant-bubble credit (got xng={} milli={})",
            p.crossings,
            p.crossing_milli
        );
    }

    // 3. End-to-end 2-generation Trainer + checkpoint resume smoke check (mixes 1P & 2P cases!).
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = TrainerConfig::nes_bubble_bobble(None);
    cfg.population = 4;
    cfg.islands = 2;
    cfg.cases_per_generation = 2;
    cfg.generations = 2;
    cfg.workers = 2;
    let mut trainer = Trainer::new(cfg, dir.path().to_path_buf()).unwrap();
    let g1 = trainer.run_generation().unwrap();
    assert_eq!(g1.summary().generation, 1);
    assert!(g1.summary().config.rom_identity.is_some());
    assert_eq!(g1.best.case.task(), CreatureTask::NesBubbleBobble);
    g1.best.validate_replay().unwrap();
    drop(trainer);

    let mut resumed = Trainer::resume(dir.path().to_path_buf()).unwrap();
    let g2 = resumed.run_generation().unwrap();
    assert_eq!(g2.summary().generation, 2);
    g2.best.validate_replay().unwrap();
    eprintln!(
        "Bubble Bobble Trainer smoke OK: gen1={:?} gen2={:?} rom_id={:?}",
        g1.summary().best_terms,
        g2.summary().best_terms,
        g2.summary().config.rom_identity
    );
}

#[test]
fn bubble_bobble_review_regressions_b2_b3_b4_n2_n4_and_short_ram() {
    use crate::duck_recipe::{Score, Visit};
    use engine_common::{NesBubbleBobbleCoursePattern, brain_controls::BubbleBobbleControls};
    use scenario_clock::duck_training::DuckProgress;

    // 1. B3 regression: Super Drunk intro ($006D == 0x0F, HP=60) awards 0 giant-bubble points;
    //    fight (0x00) -> giant bubble (0x02, HP=0) -> breakout (0x00, HP=20) -> victory ($72 != 0).
    {
        let mut ram = [0_u8; 2048];
        ram[0x0500..0x0800].fill(1);
        ram[0x0012] = 1;
        ram[0x0013] = 1;
        ram[0x0014] = 1;
        ram[0x0401] = 0x70;
        ram[0x0462] = 1;
        ram[0x002e] = 3;
        ram[0x0042] = 3;
        ram[0x006f] = 60;
        ram[0x006d] = 0x0f; // Intro phase!
        ram[0x0200] = 200;
        ram[0x0203] = 24;
        ram[0x0208] = 200;
        ram[0x020b] = 216;
        ram[0x0230] = 96;
        ram[0x0233] = 128;

        let mut adapter = BubbleBobbleAdapter::new(NesBubbleBobbleCoursePattern::BbSuperDrunk, 1);
        adapter.reset_from_ram_for_test(&ram);
        let p_intro = adapter.update_from_ram_for_test(&ram, 1);
        assert_eq!(p_intro.outcome, None);
        assert!(
            p_intro.cleared <= 1,
            "B3: intro phase $006D=0x0F must not award giant-bubble credit (cleared={})",
            p_intro.cleared
        );
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&ram, 0, 1, BubbleBobbleControls::default(), &mut obs)
            .unwrap();
        assert_eq!(obs.bb_extras[9], 0.0);

        // Normal fight -> full HP damage -> giant bubble (0x02, HP=0).
        ram[0x006d] = 0x00;
        ram[0x0030] = 0x40; // Lightning Potion
        let _ = adapter.update_from_ram_for_test(&ram, 2);
        ram[0x006f] = 0;
        ram[0x006d] = 0x02;
        let p_giant = adapter.update_from_ram_for_test(&ram, 3);
        adapter
            .encode_ram_into(&ram, 0, 3, BubbleBobbleControls::default(), &mut obs)
            .unwrap();
        assert_eq!(
            obs.bb_extras[9], 1.0,
            "giant bubble must set trapped_ratio=1"
        );
        assert_eq!(p_giant.cleared, 19); // 950 / 50

        // Breakout restores HP=20 and phase=0: trapped_ratio clears back to 0 while progress stays monotonic.
        ram[0x006f] = 20;
        ram[0x006d] = 0x00;
        let p_breakout = adapter.update_from_ram_for_test(&ram, 4);
        adapter
            .encode_ram_into(&ram, 0, 4, BubbleBobbleControls::default(), &mut obs)
            .unwrap();
        assert_eq!(obs.bb_extras[9], 0.0, "breakout must clear trapped_ratio");
        assert_eq!(
            p_breakout.cleared, 19,
            "high-water boss progress stays monotonic"
        );

        // Confirmed victory ($72 != 0) -> Exited!
        ram[0x006f] = 0;
        ram[0x006d] = 0x04;
        ram[0x0072] = 1;
        let p_win = adapter.update_from_ram_for_test(&ram, 5);
        assert_eq!(p_win.outcome, Some(ClockDuckOutcome::Exited));
        assert_eq!(p_win.crossings, 4);
    }

    // 2. B2 regression: Round 99 Crystal Ball door -> Round 100 (A0) in BbFullRun must refresh
    //    metadata, never double-count A0, and NEVER return Exited without Super Drunk victory!
    {
        let mut ram = [0_u8; 2048];
        ram[0x0500..0x0800].fill(1);
        ram[0x0012] = 1;
        ram[0x0013] = 1;
        ram[0x0014] = 1;
        ram[0x0401] = 99;
        ram[0x002e] = 3;
        ram[0x0042] = 3;
        ram[0x0200] = 192;
        ram[0x0203] = 32;
        ram[0x0208] = 192;
        ram[0x020b] = 200;
        ram[0x0068] = 1;
        ram[0x0210] = 120;
        ram[0x0213] = 128;

        let mut adapter = BubbleBobbleAdapter::new_for_round_test(
            NesBubbleBobbleCoursePattern::BbFullRun,
            99,
            true,
        );
        adapter.reset_from_ram_for_test(&ram);

        // Simulate Crystal Ball door cutscene: $0012=0, $049A=1, enemy slots cleared while inactive.
        ram[0x0012] = 0;
        ram[0x049a] = 1;
        ram[0x0068] = 0;
        let p_cut = adapter.update_from_ram_for_test(&ram, 10);
        assert_eq!(p_cut.outcome, None);

        // Enter Round 100 (A0) with 2 enemies.
        ram[0x0012] = 1;
        ram[0x0401] = 100;
        ram[0x0068] = 2;
        ram[0x006a] = 0;
        ram[0x0210] = 120;
        ram[0x0213] = 96;
        ram[0x006c] = 2;
        ram[0x006e] = 0;
        ram[0x0218] = 120;
        ram[0x021b] = 160;
        let p_a0 = adapter.update_from_ram_for_test(&ram, 20);
        assert_eq!(p_a0.outcome, None);

        // Clear all enemies on A0 -> must NOT falsely exit Full Run!
        ram[0x006a] = 0x08;
        ram[0x006e] = 0x08;
        let p_a0_clear = adapter.update_from_ram_for_test(&ram, 30);
        assert_eq!(
            p_a0_clear.outcome, None,
            "B2: clearing A0 on Full Run must not return false victory without Super Drunk"
        );
        // Next frame on A0 still must not double-count or falsely exit.
        let p_a0_next = adapter.update_from_ram_for_test(&ram, 31);
        assert_eq!(p_a0_next.outcome, None);

        // Enter Super Drunk -> still active until $0072 != 0!
        ram[0x0462] = 1;
        ram[0x006f] = 60;
        ram[0x006d] = 0;
        ram[0x0230] = 96;
        ram[0x0233] = 128;
        let p_boss = adapter.update_from_ram_for_test(&ram, 40);
        assert_eq!(p_boss.outcome, None);

        // Confirmed Super Drunk victory -> Exited at 100% (400 crossings)!
        ram[0x0072] = 1;
        let p_victory = adapter.update_from_ram_for_test(&ram, 50);
        assert_eq!(p_victory.outcome, Some(ClockDuckOutcome::Exited));
        assert_eq!(p_victory.crossings, 400);
    }

    // 3. N2 regression: living player at OAM Y == 0xF4 (vertical floor-hole wrap) remains present,
    //    and rom_tile_at($D0BE..$D11D) maps y < 32 and y >= 224 to bottom row 23 ($07E0 + col).
    {
        let mut ram = [0_u8; 2048];
        ram[0x0500..0x0800].fill(3); // rows 0..22 = rightward airflow (3)
        for c in 0..32 {
            ram[0x0500 + 23 * 32 + c] = 4; // bottom row 23 = leftward airflow (4)
        }
        assert_eq!(
            bubble_bobble::rom_tile_at(&ram, 80, 10),
            4,
            "y < 32 -> row 23"
        );
        assert_eq!(
            bubble_bobble::rom_tile_at(&ram, 80, 244),
            4,
            "y >= 224 -> row 23"
        );
        assert_eq!(
            bubble_bobble::rom_tile_at(&ram, 80, 40),
            3,
            "32..224 -> direct row"
        );

        ram[0x0012] = 1;
        ram[0x0013] = 1;
        ram[0x0014] = 1;
        ram[0x002e] = 3; // P1 alive, wrapping through OAM Y == 0xF4 at X == 80!
        ram[0x0200] = 0xf4;
        ram[0x0203] = 80;
        ram[0x0042] = 3; // P2 alive at (160, 120)
        ram[0x0208] = 120;
        ram[0x020b] = 160;
        assert!(bubble_bobble::is_player_present(&ram, 0));
        assert!(bubble_bobble::is_player_present(&ram, 1));

        let adapter = BubbleBobbleAdapter::new(NesBubbleBobbleCoursePattern::BbFullRun, 1);
        let mut obs_p1 = CreatureObservation::default();
        let mut obs_p2 = CreatureObservation::default();
        adapter
            .encode_ram_into(&ram, 0, 10, BubbleBobbleControls::default(), &mut obs_p1)
            .unwrap();
        adapter
            .encode_ram_into(&ram, 1, 10, BubbleBobbleControls::default(), &mut obs_p2)
            .unwrap();
        assert_eq!(
            obs_p2.bb_extras[14], 1.0,
            "N2: P1 crossing OAM Y=0xF4 must NOT clear P2's partner_alive"
        );
        assert!(
            obs_p2.bb_extras[15] < -0.1,
            "N2: P2 must still see wrapping P1 to the left (dx={})",
            obs_p2.bb_extras[15]
        );
        // P1 at Y=0xF4 -> center Y = 0xF4.wrapping_add(8) = 252 (>= 224) -> row 23 -> airflow (-1, 0).
        assert_eq!(obs_p1.bb_extras[7], -1.0);
        // P1 at Y=4 (top of screen after wrap) -> center Y = 12 (< 32) -> row 23 -> airflow (-1, 0).
        ram[0x0200] = 4;
        adapter
            .encode_ram_into(&ram, 0, 11, BubbleBobbleControls::default(), &mut obs_p1)
            .unwrap();
        assert_eq!(obs_p1.bb_extras[7], -1.0);
    }

    // 4. B4 + short-RAM guard regression: live adapter sync_live_stage_from_ram tracks denominators
    //    across kills and round transitions, and observe_seat_for_live(&[], ...) errors without panic.
    {
        let mut ram = [0_u8; 2048];
        ram[0x0500..0x0800].fill(1);
        ram[0x0012] = 1;
        ram[0x0013] = 1;
        ram[0x0014] = 1;
        ram[0x0401] = 1;
        ram[0x040e] = 20; // hurry timer started at 20
        ram[0x002e] = 3;
        ram[0x0200] = 192;
        ram[0x0203] = 48;
        // 3 enemies initially
        for i in 0..3 {
            ram[0x0068 + i * 4] = 1;
            ram[0x0210 + i * 8] = 160;
            ram[0x0213 + i * 8] = 80 + (i as u8) * 32;
        }
        let mut train = BubbleBobbleAdapter::new(NesBubbleBobbleCoursePattern::BbRound1, 1);
        let mut live = BubbleBobbleAdapter::new_live(true);
        train.reset_from_ram_for_test(&ram);
        live.sync_live_stage_from_ram(&ram);

        // Kill 1 enemy and decay hurry timer 20 -> 18.
        ram[0x006a] = 0x08;
        ram[0x040e] = 18;
        let _ = train.update_from_ram_for_test(&ram, 10);
        live.update_live_velocities(&ram);
        live.sync_live_stage_from_ram(&ram);

        let mut t_obs = CreatureObservation::default();
        let mut l_obs = CreatureObservation::default();
        train
            .encode_ram_into(&ram, 0, 10, BubbleBobbleControls::default(), &mut t_obs)
            .unwrap();
        live.encode_ram_into(&ram, 0, 10, BubbleBobbleControls::default(), &mut l_obs)
            .unwrap();
        assert_eq!(
            t_obs.bb_extras, l_obs.bb_extras,
            "B4: live must match training"
        );
        assert!(
            live.observe_seat_for_live(&[], 0, BubbleBobbleControls::default(), &mut l_obs)
                .is_err(),
            "short RAM buffer must return Err without panicking"
        );
    }

    // 5. N4 regression: Visit::validate_replay must reject missing P2 controls on 2P visits and
    //    reject extraneous P2 controls on 1P or scripted visits.
    {
        let seed_1p = (1..10_000_u64)
            .find(|&s| !NesBubbleBobbleCoursePattern::BbRound1.start_two_player(s))
            .expect("1P seed");
        let seed_2p = (1..10_000_u64)
            .find(|&s| NesBubbleBobbleCoursePattern::BbRound1.start_two_player(s))
            .expect("2P seed");
        let expected = 6_u64.div_ceil(u64::from(spacewars_ai::c3::DECISION_TICKS)) as usize;
        let make_visit = |case: CreatureCase, p2: Vec<BubbleBobbleControls>| {
            let progress = DuckProgress {
                tick: 6,
                outcome: Some(ClockDuckOutcome::Fell),
                ..Default::default()
            };
            Visit {
                case,
                reference: None,
                progress,
                score: Score::of_for_case(progress, case),
                invalid_decisions: 0,
                decision_ticks: spacewars_ai::c3::DECISION_TICKS,
                controls: Vec::new(),
                crow_controls: Vec::new(),
                tank_controls: Vec::new(),
                enemy_tank_controls: Vec::new(),
                spaceling_controls: Vec::new(),
                ship_controls: Vec::new(),
                enemy_ship_controls: Vec::new(),
                contra_controls: Vec::new(),
                smb2_controls: Vec::new(),
                bb_controls: vec![BubbleBobbleControls::default(); expected],
                bb_p2_controls: p2,
                smb3_controls: Vec::new(),
                lf_controls: Vec::new(),
                lf_p2_controls: Vec::new(),
                behavior: None,
            }
        };
        let case_1p = CreatureCase::NesBubbleBobble(NesBubbleBobbleCase::seeded(
            seed_1p,
            NesBubbleBobbleCoursePattern::BbRound1,
            false,
        ));
        let case_2p = CreatureCase::NesBubbleBobble(NesBubbleBobbleCase::seeded(
            seed_2p,
            NesBubbleBobbleCoursePattern::BbRound1,
            false,
        ));
        assert!(make_visit(case_1p, Vec::new()).validate_replay().is_ok());
        assert!(
            make_visit(case_1p, vec![BubbleBobbleControls::default(); expected])
                .validate_replay()
                .is_err(),
            "N4: 1P visit with extraneous bb_p2_controls must fail validation"
        );
        assert!(
            make_visit(case_2p, vec![BubbleBobbleControls::default(); expected])
                .validate_replay()
                .is_ok()
        );
        assert!(
            make_visit(case_2p, Vec::new()).validate_replay().is_err(),
            "N4: 2P visit missing bb_p2_controls must fail validation"
        );
    }
}

#[test]
fn smb3_curriculum_stages_and_controls_validate_cleanly() {
    use super::smb3::{
        self, SMB3_STAGES, controls_to_buttons, read_smb3_tile, stage_sequence_for_case,
        start_stage_spec,
    };
    use engine_common::{
        CoursePattern, CreatureTask, NesSmb3CoursePattern, brain_controls::Smb3Controls,
    };
    use engine_nes::ControllerButtons;

    assert_eq!(SMB3_STAGES.len(), 90);
    for world in 0..8_u8 {
        let count = SMB3_STAGES.iter().filter(|s| s.world == world).count();
        assert!(
            count >= 8,
            "world {} has too few stages ({count})",
            world + 1
        );
    }
    for stage in SMB3_STAGES {
        assert_eq!(stage.x & 0x0f, 0, "stage {} X unaligned", stage.label);
        assert_eq!(stage.y & 0x0f, 0, "stage {} Y unaligned", stage.label);
    }

    assert_eq!(CreatureTask::NesSmb3.tier_count(), 10);
    for (idx, pattern) in NesSmb3CoursePattern::CURRICULUM.iter().enumerate() {
        assert_eq!(pattern.tier() as usize, idx);
        assert_eq!(NesSmb3CoursePattern::from_tier(idx as u8), Some(*pattern));
        assert_eq!(
            CoursePattern::parse_slug(pattern.slug()),
            Some(CoursePattern::NesSmb3(*pattern))
        );
        let route = stage_sequence_for_case(*pattern, 123);
        assert_eq!(route.len(), usize::from(pattern.stages_to_clear()));
        let start = start_stage_spec(*pattern, 123);
        assert_eq!(start, SMB3_STAGES[route[0]]);
    }
    let full_route = stage_sequence_for_case(NesSmb3CoursePattern::Smb3FullGame, 1);
    assert_eq!(SMB3_STAGES[full_route[0]].label, "1-1");
    assert_eq!(SMB3_STAGES[*full_route.last().unwrap()].label, "8-Bowser");

    let btns = controls_to_buttons(Smb3Controls {
        move_x_milli: 800,
        move_y_milli: -600,
        jump: true,
        action: true,
    });
    assert_eq!(
        btns,
        ControllerButtons::RIGHT
            | ControllerButtons::DOWN
            | ControllerButtons::A
            | ControllerButtons::B
    );
    let up_left = controls_to_buttons(Smb3Controls {
        move_x_milli: -500,
        move_y_milli: 500,
        jump: false,
        action: false,
    });
    assert_eq!(up_left, ControllerButtons::LEFT | ControllerButtons::UP);

    let mut ram = [0_u8; 0x800];
    let mut prg_ram = [0_u8; 0x2000];
    prg_ram[2 * 0x1b0 + 20 * 16 + 5] = 0x40; // Coin
    prg_ram[2 * 0x1b0 + 21 * 16 + 5] = 0x67; // Brick
    assert_eq!(read_smb3_tile(&ram, &prg_ram, 37, 20), 0x40);
    assert_eq!(read_smb3_tile(&ram, &prg_ram, 37, 21), 0x67);
    ram[0x0567] = 64; // P-switch active
    assert_eq!(read_smb3_tile(&ram, &prg_ram, 37, 20), 0x67);
    assert_eq!(read_smb3_tile(&ram, &prg_ram, 37, 21), 0x40);

    ram[0x0567] = 0;
    ram[0x03ef] = 1; // Vertical level
    prg_ram[3 * 0x0f0 + 4 * 16 + 7] = 0x99;
    assert_eq!(read_smb3_tile(&ram, &prg_ram, 7, 49), 0x99);

    // B4: Boss IDs and per-boss health/damage decoding (never Bowser $0669 animation byte).
    assert!(smb3::is_boss_object(0x0e)); // Koopalings
    assert!(smb3::is_boss_object(0x18)); // Bowser
    assert!(smb3::is_boss_object(0x4b)); // Boom Boom (ground)
    assert!(smb3::is_boss_object(0x4c)); // Boom Boom (winged)
    assert!(!smb3::is_boss_object(0x34));
    assert!(!smb3::is_boss_object(0xb8));

    let mut boss_ram = [0_u8; 0x800];
    let mut boss_wram = [0_u8; 0x2000];
    // Bowser starts at $7CF6 = 0x22; cycling $0669 animation pose 0..8 earns 0 hits!
    boss_wram[0x1cf6 + 3] = 0x22;
    for anim in 0..=8_u8 {
        boss_ram[0x0669 + 3] = anim;
        let (hits, hp) = smb3::boss_damage_and_hp(0x18, 3, &boss_ram, &boss_wram);
        assert_eq!(hits, 0, "Bowser animation pose {anim} must earn 0 hits");
        assert!((hp - 1.0).abs() < 1e-5);
    }
    // Real fireball hits on Bowser decrement $7CF6:
    boss_wram[0x1cf6 + 3] = 0x11; // 17/34 HP remaining
    let (bhits, bhp) = smb3::boss_damage_and_hp(0x18, 3, &boss_ram, &boss_wram);
    assert!(bhits > 0 && bhp < 0.55);

    // Boom Boom ($4B): starts $9A = 2, $7CF6 = 0x25 -> 0 hits; 2 stomps ($9A = 4) -> 2 hits, 1/3 HP.
    boss_ram[0x009a + 4] = 2;
    boss_wram[0x1cf6 + 4] = 0x25;
    assert_eq!(
        smb3::boss_damage_and_hp(0x4b, 4, &boss_ram, &boss_wram),
        (0, 1.0)
    );
    boss_ram[0x009a + 4] = 4;
    let (bb_hits, bb_hp) = smb3::boss_damage_and_hp(0x4b, 4, &boss_ram, &boss_wram);
    assert_eq!(bb_hits, 2);
    assert!((bb_hp - (1.0 / 3.0)).abs() < 1e-4);

    // Koopaling ($0E): starts $7F = 0, $7CF6 = 10 -> 0 hits; 2 stomps ($7F = 2) -> 2 hits, 1/3 HP.
    boss_ram[0x007f + 2] = 0;
    boss_wram[0x1cf6 + 2] = 10;
    assert_eq!(
        smb3::boss_damage_and_hp(0x0e, 2, &boss_ram, &boss_wram),
        (0, 1.0)
    );
    boss_ram[0x007f + 2] = 2;
    let (k_hits, k_hp) = smb3::boss_damage_and_hp(0x0e, 2, &boss_ram, &boss_wram);
    assert_eq!(k_hits, 2);
    assert!((k_hp - (1.0 / 3.0)).abs() < 1e-4);

    // Q2: Packed smb3_controls replay serialization & validation error paths.
    {
        use crate::duck_recipe::{Score, Visit};
        use engine_common::ClockDuckOutcome;
        use scenario_clock::duck_training::DuckProgress;

        let case = crate::creature_task::CreatureCase::NesSmb3(super::NesSmb3Case::seeded(
            7,
            NesSmb3CoursePattern::Smb3_1_1,
            false,
        ));
        let expected = 4_u64.div_ceil(u64::from(spacewars_ai::c3::DECISION_TICKS)) as usize;
        let valid_visit = Visit {
            case,
            reference: None,
            progress: DuckProgress {
                tick: 4,
                outcome: Some(ClockDuckOutcome::Fell),
                ..Default::default()
            },
            score: Score::of_for_case(
                DuckProgress {
                    tick: 4,
                    outcome: Some(ClockDuckOutcome::Fell),
                    ..Default::default()
                },
                case,
            ),
            invalid_decisions: 0,
            decision_ticks: spacewars_ai::c3::DECISION_TICKS,
            controls: Vec::new(),
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: vec![
                Smb3Controls {
                    move_x_milli: 1000,
                    move_y_milli: -500,
                    jump: true,
                    action: true,
                };
                expected
            ],
            lf_controls: Vec::new(),
            lf_p2_controls: Vec::new(),
            behavior: None,
        };
        valid_visit.validate_replay().unwrap();
        let json = serde_json::to_string(&valid_visit).unwrap();
        let decoded: Visit = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.smb3_controls, valid_visit.smb3_controls);

        // Trace-length mismatch must fail.
        let mut short = valid_visit.clone();
        short.smb3_controls.pop();
        assert!(short.validate_replay().is_err());

        // Foreign control channel populated must fail.
        let mut foreign = valid_visit.clone();
        foreign.bb_controls.push(Default::default());
        assert!(foreign.validate_replay().is_err());

        // Malformed packed payload (non-multiple-of-5 bytes and invalid flag bits) must fail deserialize.
        let mut bad_len: serde_json::Value = serde_json::from_str(&json).unwrap();
        bad_len["smb3_controls"] = serde_json::json!("AAAA"); // 3 bytes
        assert!(serde_json::from_value::<Visit>(bad_len).is_err());

        let mut bad_flags: serde_json::Value = serde_json::from_str(&json).unwrap();
        // 5 bytes: [0, 0, 0, 0, 0x04] -> bit 2 invalid!
        bad_flags["smb3_controls"] = serde_json::json!("AAAAAAQ=");
        assert!(serde_json::from_value::<Visit>(bad_flags).is_err());
    }
}

#[test]
#[ignore = "requires external user-supplied US NTSC Super Mario Bros. 3 ROM"]
fn real_rom_smb3_all_90_stages_boot_and_trainer_roundtrip() {
    use super::{
        NesGameAdapter, NesSmb3Case,
        smb3::{self, SMB3_STAGES, Smb3Adapter, is_smb3_gameplay_active, matches_stage_identity},
    };
    use crate::{
        creature_task::EpisodeDriver,
        trainer::{Trainer, TrainerConfig},
    };
    use engine_common::{CoursePattern, CreatureTask, NesSmb3CoursePattern};
    use engine_nes::{AudioOutput, MachineConfig, NesMachine, VideoOutput};
    use engine_rapier::world::polar::policy::ObjectKind;
    use spacewars_ai::c3::{C3Genome, C3State, CreatureObservation};

    let image = smb3::resolve_rom().expect("local US NTSC SMB3 ROM");
    assert!(smb3::is_smb3_cartridge(&image, None));

    // N1: Verify bank-local $A120 stomp immunity against real PRG-ROM bytes.
    let prg = image.prg_rom();
    assert!(
        !smb3::object_is_unstompable(0x72, prg),
        "Goomba must be stompable"
    );
    assert!(
        !smb3::object_is_unstompable(0x70, prg),
        "Buzzy Beetle must be stompable"
    );
    assert!(
        smb3::object_is_unstompable(0x71, prg),
        "Spiny must be unstompable"
    );
    assert!(
        smb3::object_is_unstompable(0xa6, prg),
        "Pipe Piranha Plant must be unstompable"
    );

    // B1 + Q1: All 90 stages x BOTH timing variants (180 boots) must hit exact expected
    // (world, tileset, lay_ptr) identity, start Small Mario naturally, and produce finite obs.
    let mut obs = CreatureObservation::default();
    for variant in [0_u8, 1_u8] {
        for (idx, stage) in SMB3_STAGES.iter().enumerate() {
            let mut machine = NesMachine::power_on(
                (*image).clone(),
                MachineConfig {
                    video: VideoOutput::Disabled,
                    audio: AudioOutput::Disabled,
                    ..MachineConfig::default()
                },
            );
            let mut adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3_1_1, 1);
            adapter.set_test_route(vec![idx]);
            adapter
                .boot_to_gameplay(&mut machine, 1, variant)
                .unwrap_or_else(|e| {
                    panic!(
                        "stage [{idx}] {} (v={variant}) failed to boot: {e}",
                        stage.label
                    )
                });
            assert!(
                is_smb3_gameplay_active(&machine),
                "stage [{idx}] {} (v={variant}) should be in active gameplay",
                stage.label
            );
            assert!(
                matches_stage_identity(&machine, *stage),
                "stage [{idx}] {} (v={variant}) landed on wrong stage identity (world={}, ts=0x{:02x}, lay=0x{:04x})",
                stage.label,
                machine.bus().ram()[0x0727] + 1,
                machine.bus().ram()[0x070a],
                u16::from(machine.bus().ram()[0x0065])
                    | (u16::from(machine.bus().ram()[0x0066]) << 8),
            );
            smb3::build_smb3_observation(&machine, Default::default(), &mut obs)
                .unwrap_or_else(|e| panic!("stage [{idx}] {} obs failed: {e}", stage.label));
            assert!(
                obs.self_goal.iter().all(|v| v.is_finite())
                    && obs.smb3_extras.iter().all(|v| v.is_finite()),
                "stage [{idx}] {} produced non-finite observation",
                stage.label
            );
            assert_eq!(
                machine.bus().ram()[0x00ed],
                0,
                "stage [{idx}] {} should start Small Mario naturally",
                stage.label
            );
            // N2: 4-1 (idx 29) opening must NOT point goal backward to (0,0) via World 4 helper $47.
            if idx == 29 && variant == 0 {
                assert!(
                    obs.self_goal[0] > 0.0,
                    "4-1 goal vector must point forward (+x), not to W4 helper $47 at (0,0); got {:?}",
                    &obs.self_goal[..2]
                );
                assert!(
                    !obs.objects
                        .iter()
                        .any(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5),
                    "4-1 opening must not expose $47 as ClockExit"
                );
            }
        }
    }

    let mut ep = NesEpisode::new_smb3_with_rom(
        NesSmb3Case::seeded(1, NesSmb3CoursePattern::Smb3_1_1, false),
        EpisodeDriver::Scripted,
        VideoOutput::Enabled,
        Arc::clone(&image),
    )
    .expect("1-1 display episode");
    assert!(ep.native_video_frame().is_some());
    for _ in 0..360 {
        let p = ep.step_action(ep.adapter.default_action());
        if p.outcome.is_some() {
            break;
        }
    }
    assert!(
        ep.progress().cleared > 0 || ep.progress().crossing_milli > 200,
        "scripted Mario should advance on 1-1, got {:?}",
        ep.progress()
    );

    let dir = tempfile::tempdir().unwrap();
    let mut cfg = TrainerConfig::nes_smb3(None);
    cfg.population = 4;
    cfg.islands = 2;
    cfg.cases_per_generation = 1;
    cfg.generations = 2;
    cfg.workers = 1;
    cfg.case_mix = vec![CoursePattern::NesSmb3(NesSmb3CoursePattern::Smb3_1_1)];
    smb3::register_rom_image(Arc::clone(&image));
    let mut trainer = Trainer::new(cfg, dir.path().to_path_buf()).expect("start SMB3 trainer");
    let g1 = trainer.run_generation().expect("gen 1");
    assert_eq!(g1.summary().generation, 1);
    assert!(g1.summary().config.rom_identity.is_some());
    assert_eq!(g1.best.case.task(), CreatureTask::NesSmb3);
    g1.best.validate_replay().unwrap();
    let champ = Trainer::read_champion(dir.path()).expect("read champion");
    let mut state = C3State::default();
    let out = champ.infer(&obs, &mut state).expect("SMB3 champion infer");
    assert!(out.iter().all(|v| v.is_finite()));
    drop(trainer);
    let mut resumed = Trainer::resume(dir.path().to_path_buf()).expect("resume SMB3 trainer");
    let g2 = resumed.run_generation().expect("gen 2");
    assert_eq!(g2.summary().generation, 2);
    g2.best.validate_replay().unwrap();
    let _ = C3Genome::from_json(&champ.to_json().unwrap()).unwrap();
}

#[test]
#[ignore = "requires external user-supplied US NTSC Super Mario Bros. 3 ROM"]
fn real_rom_smb3_transitions_powerups_and_phase_divergence() {
    use super::{
        NesGameAdapter, NesSmb3Case,
        smb3::{self, SMB3_STAGES, Smb3Adapter, is_smb3_gameplay_active, matches_stage_identity},
    };
    use crate::creature_task::EpisodeDriver;
    use engine_common::{ClockDuckOutcome, CoursePattern, CreatureTask, NesSmb3CoursePattern};
    use engine_nes::{
        AudioOutput, ControllerButtons, FrameInput, MachineConfig, NesMachine, VideoOutput,
    };
    use engine_rapier::world::polar::policy::ObjectKind;
    use spacewars_ai::c3::{C3Genome, CreatureObservation};

    let image = smb3::resolve_rom().expect("local US NTSC SMB3 ROM");

    // 1. Phase A vs Phase B boot divergence (variant 0 vs variant 1).
    let mut m0 = NesMachine::power_on(
        (*image).clone(),
        MachineConfig {
            video: VideoOutput::Disabled,
            audio: AudioOutput::Disabled,
            ..MachineConfig::default()
        },
    );
    let mut m1 = NesMachine::power_on(
        (*image).clone(),
        MachineConfig {
            video: VideoOutput::Disabled,
            audio: AudioOutput::Disabled,
            ..MachineConfig::default()
        },
    );
    let a0 = Smb3Adapter::new(NesSmb3CoursePattern::Smb3_1_1, 1);
    a0.boot_to_gameplay(&mut m0, 1, 0).unwrap();
    a0.boot_to_gameplay(&mut m1, 1, 1).unwrap();
    assert_ne!(
        m0.bus().ram(),
        m1.bus().ram(),
        "Phase A (variant=0) and Phase B (variant=1) must diverge in post-boot timing/RNG state"
    );

    // 2. Live 1-1 scripted run must see real Goomba/Koopa hazards, solid terrain, and SpecialObj velocity (N3).
    let mut ep_1_1 = NesEpisode::new_smb3_with_rom(
        NesSmb3Case::seeded(1, NesSmb3CoursePattern::Smb3_1_1, false),
        EpisodeDriver::Scripted,
        VideoOutput::Disabled,
        Arc::clone(&image),
    )
    .unwrap();
    let mut obs = CreatureObservation::default();
    // N3: Inject a moving SpecialObj 0x05 projectile, a harmless 0x06 bubble, and a 0x10 Magic Wand.
    {
        let cam_lo = ep_1_1.machine().bus().ram()[0x00fd];
        let px_lo = ep_1_1.machine().bus().ram()[0x0090];
        let py_hi = ep_1_1.machine().bus().ram()[0x0087];
        let py_lo = ep_1_1.machine().bus().ram()[0x00a2];
        let cart = ep_1_1.machine_mut().bus_mut().cartridge_mut();
        cart.cpu_write(0x7fc6, 0x05); // slot 0: enemy projectile
        cart.cpu_write(0x7fd5, py_hi);
        cart.cpu_write(0x7fc7, 0x06); // slot 1: harmless bubble
        cart.cpu_write(0x7fd6, py_hi);
        cart.cpu_write(0x7fc8, 0x10); // slot 2: Airship Magic Wand (ClockExit)
        cart.cpu_write(0x7fd7, py_hi);
        let ram = ep_1_1.machine_mut().bus_mut().ram_mut();
        ram[0x05c9] = px_lo.wrapping_add(32).max(cam_lo.wrapping_add(16));
        ram[0x05bf] = py_lo;
        ram[0x05dd] = 16; // +60 px/s X velocity
        ram[0x05d3] = (-8_i8) as u8; // +30 px/s Y-up velocity
        ram[0x05ca] = px_lo.wrapping_add(24);
        ram[0x05c0] = py_lo;
        ram[0x05cb] = px_lo.wrapping_add(48);
        ram[0x05c1] = py_lo;
        smb3::build_smb3_observation(ep_1_1.machine(), Default::default(), &mut obs).unwrap();
        let moving_sp = obs.objects.iter().find(|r| {
            r[0] > 0.5
                && r[ObjectKind::Sun as usize] > 0.5
                && r[16] > 0.5
                && (r[11].abs() > 1e-3 || r[12].abs() > 1e-3)
        });
        assert!(
            moving_sp.is_some(),
            "N3: SpecialObj 0x05 must carry non-zero velocity from $05DD/$05D3"
        );
        assert!(
            obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5),
            "N3/N2: SpecialObj 0x10 (Magic Wand) must be exposed as ClockExit"
        );
        // Clean up injected SpecialObj slots before running scripted 1-1.
        let cart = ep_1_1.machine_mut().bus_mut().cartridge_mut();
        cart.cpu_write(0x7fc6, 0);
        cart.cpu_write(0x7fc7, 0);
        cart.cpu_write(0x7fc8, 0);
    }

    let mut saw_terrain = false;
    let mut saw_hazard = false;
    for _ in 0..360 {
        if ep_1_1.controls_active() {
            smb3::build_smb3_observation(ep_1_1.machine(), Default::default(), &mut obs).unwrap();
            if obs.geometry.cells.iter().any(|c| c[1] > 0.0) {
                saw_terrain = true;
            }
            if obs
                .objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::Sun as usize] > 0.5 && r[16] > 0.5)
            {
                saw_hazard = true;
            }
        }
        let p = ep_1_1.step_action(ep_1_1.adapter.default_action());
        if p.outcome.is_some() {
            break;
        }
    }
    assert!(
        saw_terrain,
        "1-1 observation must encode solid terrain cells"
    );
    assert!(
        saw_hazard,
        "1-1 observation must encode active enemy hazards (Goomba/Koopa)"
    );

    // 3. Same-world transition (1-1 -> 1-2): natural suit propagation ($00ED only, NOT $0746),
    //    exact 1-2 identity, and B5 inventory filter (Hammer 0x0B kept, Warp Whistle 0x0C stripped).
    let mut ep_w1 = NesEpisode::new_smb3_with_rom(
        NesSmb3Case::seeded(1, NesSmb3CoursePattern::Smb3World1, false),
        EpisodeDriver::External,
        VideoOutput::Disabled,
        Arc::clone(&image),
    )
    .unwrap();
    {
        let cart = ep_w1.machine_mut().bus_mut().cartridge_mut();
        cart.cpu_write(0x7d80, 0x0b); // Hammer (must survive!)
        cart.cpu_write(0x7d81, 0x0c); // Warp Whistle (must be stripped!)
        let ram = ep_w1.machine_mut().bus_mut().ram_mut();
        ram[0x00ed] = 1; // Only set in-stage suit; SMB3's $8F38 must copy it to $0746 naturally!
        ram[0x0746] = 0;
        ram[0x0014] = 1; // Level_ExitToMap = 1
        ram[0x0713] = 0; // Map_ReturnStatus = 0 (cleared)
    }
    let mut entered_1_2 = false;
    for _ in 0..800 {
        let p = ep_w1.step_action(ep_w1.adapter.default_action());
        assert_eq!(
            p.outcome, None,
            "1-1 -> 1-2 clear transition must not end episode early"
        );
        if p.landings == 1
            && ep_w1.controls_active()
            && matches_stage_identity(ep_w1.machine(), SMB3_STAGES[1])
        {
            entered_1_2 = true;
            break;
        }
    }
    assert!(
        entered_1_2,
        "harness must auto-navigate World 1 Map from 1-1 into exact stage 1-2"
    );
    assert_eq!(
        ep_w1.machine().bus().ram()[0x00ed],
        1,
        "naturally carried Super Mario suit ($00ED -> $0746 -> $00ED) must persist into 1-2"
    );
    assert_eq!(
        ep_w1.machine().bus().cartridge().prg_ram()[0x7d80 - 0x6000],
        0x0b,
        "B5: Hammer (0x0B) must NOT be stripped from World Map inventory"
    );
    assert_eq!(
        ep_w1.machine().bus().cartridge().prg_ram()[0x7d81 - 0x6000],
        0,
        "B5: Warp Whistle (0x0C) must be stripped from World Map inventory"
    );

    // 4. B2 Cross-world Airship -> next World transition (1-Airship -> 2-1) with exact stage identity
    //    (ts=0x09, lay=0xD189, NOT 2-Airship 0x0A/0xD71C!) and natural Fire suit propagation.
    let mut cross_machine = NesMachine::power_on(
        (*image).clone(),
        MachineConfig {
            video: VideoOutput::Disabled,
            audio: AudioOutput::Disabled,
            ..MachineConfig::default()
        },
    );
    let mut cross_adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3FullGame, 1);
    cross_adapter.set_test_route(vec![7, 8]); // 1-Airship -> 2-1
    cross_adapter
        .boot_to_gameplay(&mut cross_machine, 1, 0)
        .unwrap();
    cross_adapter.reset_episode_tracker(&cross_machine);
    assert!(matches_stage_identity(&cross_machine, SMB3_STAGES[7]));
    {
        let ram = cross_machine.bus_mut().ram_mut();
        ram[0x00ed] = 2; // Natural in-stage Fire Mario ($0746 left 0 to test native propagation!)
        ram[0x0746] = 0;
        ram[0x073c] = 1; // Map_EnterKingRoom set on Airship clear
        ram[0x0014] = 1; // Level_ExitToMap = 1
        ram[0x0713] = 0; // Cleared!
    }
    let mut entered_2_1 = false;
    for tick in 1..=900_u64 {
        let seq = 10_000_u64 + tick;
        let btns = cross_adapter
            .menu_override_buttons(&mut cross_machine, tick)
            .unwrap_or(ControllerButtons::NONE);
        cross_machine
            .run_frame_with_input(FrameInput::new(seq, [btns, ControllerButtons::NONE]))
            .unwrap();
        let prog =
            cross_adapter.update_after_step(&cross_machine, tick, cross_adapter.default_action());
        assert_eq!(
            prog.outcome,
            None,
            "1-Airship -> 2-1 transition must not fail (world={}, tileset=0x{:02x}, lay=0x{:04x}, map_op=0x{:02x})",
            cross_machine.bus().ram()[0x0727] + 1,
            cross_machine.bus().ram()[0x070a],
            u16::from(cross_machine.bus().ram()[0x0065])
                | (u16::from(cross_machine.bus().ram()[0x0066]) << 8),
            cross_machine.bus().ram()[0x0729],
        );
        if prog.landings == 1 && is_smb3_gameplay_active(&cross_machine) {
            assert!(
                matches_stage_identity(&cross_machine, SMB3_STAGES[8]),
                "B2: 1-Airship -> 2-1 must enter exact stage 2-1 (ts=0x09, lay=0xD189), \
                 got world={}, ts=0x{:02x}, lay=0x{:04x}",
                cross_machine.bus().ram()[0x0727] + 1,
                cross_machine.bus().ram()[0x070a],
                u16::from(cross_machine.bus().ram()[0x0065])
                    | (u16::from(cross_machine.bus().ram()[0x0066]) << 8),
            );
            entered_2_1 = true;
            break;
        }
    }
    assert!(
        entered_2_1,
        "B2: harness must transition cleanly across World boundary 1-Airship -> 2-1"
    );
    assert_eq!(
        cross_machine.bus().ram()[0x00ed],
        2,
        "naturally carried Fire Mario suit must survive 1-Airship -> 2-1 world switch"
    );

    // 5. B3: Repeated sub-area door cycling must NOT farm progress and must hit stall TimedOut.
    {
        let mut door_machine = NesMachine::power_on(
            (*image).clone(),
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );
        let mut door_adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3_1_1, 1);
        door_adapter.set_test_route(vec![35]); // 4-6 (giant/small door world)
        door_adapter
            .boot_to_gameplay(&mut door_machine, 1, 0)
            .unwrap();
        door_adapter.reset_episode_tracker(&door_machine);
        let lay_a = (
            door_machine.bus().ram()[0x0065],
            door_machine.bus().ram()[0x0066],
        );
        let lay_b = (0xda_u8, 0xc1_u8); // second room $C1DA
        let mut peak_after_first_loop = 0_u32;
        let mut timed_out = false;
        for tick in 1..=1_000_u64 {
            let ram = door_machine.bus_mut().ram_mut();
            // Alternate between room A and room B every 20 ticks, walking 16 px inside each room.
            let in_b = ((tick / 20) & 1) == 1;
            let (lo, hi) = if in_b { lay_b } else { lay_a };
            ram[0x0065] = lo;
            ram[0x0066] = hi;
            let local_x = 40 + ((tick % 20) as u16) * 2;
            ram[0x0075] = (local_x >> 8) as u8;
            ram[0x0090] = local_x as u8;
            let prog =
                door_adapter.update_after_step(&door_machine, tick, door_adapter.default_action());
            let total_seg = prog.crossings * 1000 + prog.crossing_milli;
            if tick == 45 {
                peak_after_first_loop = total_seg;
            } else if tick > 45 {
                assert_eq!(
                    total_seg, peak_after_first_loop,
                    "B3: revisiting rooms A/B after first loop must earn 0 new progress (tick={tick})"
                );
            }
            if prog.outcome == Some(ClockDuckOutcome::TimedOut) {
                timed_out = true;
                break;
            }
        }
        assert!(
            timed_out,
            "B3: door-loop cycling must terminate with TimedOut"
        );
    }

    // 6. B4: Bowser entrance animation ($0669 cycling) must earn ZERO boss damage credit.
    {
        let mut bowser_machine = NesMachine::power_on(
            (*image).clone(),
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );
        let mut bowser_adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3_1_1, 1);
        bowser_adapter.set_test_route(vec![89]); // 8-Bowser
        bowser_adapter
            .boot_to_gameplay(&mut bowser_machine, 1, 0)
            .unwrap();
        bowser_adapter.reset_episode_tracker(&bowser_machine);
        // Place an active Bowser (ID $18) in slot 3 with full PRG-RAM HP ($7CF6 = 0x22)
        // and cycle $0669 animation states 0..=8 without damaging him.
        bowser_machine
            .bus_mut()
            .cartridge_mut()
            .cpu_write(0x7cf6 + 3, 0x22);
        {
            let ram = bowser_machine.bus_mut().ram_mut();
            ram[0x0661 + 3] = 2; // active
            ram[0x0671 + 3] = 0x18; // Bowser
            ram[0x0076 + 3] = ram[0x0075];
            ram[0x0091 + 3] = ram[0x0090].saturating_add(48);
            ram[0x0088 + 3] = ram[0x0087];
            ram[0x00a3 + 3] = ram[0x00a2];
        }
        let baseline =
            bowser_adapter.update_after_step(&bowser_machine, 1, bowser_adapter.default_action());
        for pose in 0..=8_u8 {
            bowser_machine.bus_mut().ram_mut()[0x0669 + 3] = pose;
            let p = bowser_adapter.update_after_step(
                &bowser_machine,
                2 + u64::from(pose),
                bowser_adapter.default_action(),
            );
            assert_eq!(
                (p.crossings, p.crossing_milli),
                (baseline.crossings, baseline.crossing_milli),
                "B4: Bowser $0669 animation pose {pose} must earn 0 progress"
            );
            smb3::build_smb3_observation(&bowser_machine, Default::default(), &mut obs).unwrap();
            assert_eq!(obs.smb3_extras[14], 1.0, "Bowser must set boss_active=1");
            assert!(
                (obs.smb3_extras[15] - 1.0).abs() < 1e-4,
                "Bowser full HP must report 1.0 during entrance pose {pose}, got {}",
                obs.smb3_extras[15]
            );
        }
    }

    // 7. Q1: Strict 1-life enforcement even after collecting a 1-Up extra life.
    {
        let mut life_machine = NesMachine::power_on(
            (*image).clone(),
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );
        let mut life_adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3_1_1, 1);
        life_adapter
            .boot_to_gameplay(&mut life_machine, 1, 0)
            .unwrap();
        life_adapter.reset_episode_tracker(&life_machine);
        let start_lives = life_machine.bus().ram()[0x0736];
        // Collect a 1-Up: lives increases by 1.
        life_machine.bus_mut().ram_mut()[0x0736] = start_lives + 1;
        assert_eq!(
            life_adapter
                .update_after_step(&life_machine, 1, life_adapter.default_action())
                .outcome,
            None
        );
        // Lose a life back down to start_lives -> must STILL end immediately with Fell!
        life_machine.bus_mut().ram_mut()[0x0736] = start_lives;
        assert_eq!(
            life_adapter
                .update_after_step(&life_machine, 2, life_adapter.default_action())
                .outcome,
            Some(ClockDuckOutcome::Fell),
            "Q1: losing a life after collecting a 1-Up must still terminate visit with Fell"
        );
    }

    // 8. B7: evaluate_held_out_for_task_with_rom uses the explicitly validated ROM across
    //    candidate, scripted, and random suites without consulting fallback discovery.
    {
        let genome = C3Genome::random_for_binding(
            42,
            0,
            engine_common::brain_controls::BrainBinding::smb3(),
        );
        let report = crate::duck_recipe::evaluate_held_out_for_task_with_rom(
            CreatureTask::NesSmb3,
            &genome,
            7,
            1,
            Some(CoursePattern::NesSmb3(NesSmb3CoursePattern::Smb3_1_1)),
            None,
            Some(Arc::clone(&image)),
        )
        .expect("evaluate_held_out_for_task_with_rom with explicit validated ROM");
        assert_eq!(report.candidate.episodes, 2);
        assert_eq!(report.scripted.episodes, 2);
        assert_eq!(report.random.episodes, 2);
    }
}

#[test]
fn life_force_curriculum_controls_and_replay_validation() {
    use super::{NesLifeForceCase, life_force};
    use crate::duck_recipe::{Score, Visit};
    use engine_common::{
        ClockDuckOutcome, CoursePattern, CreatureTask, NesLifeForceCoursePattern,
        brain_controls::LifeForceControls,
    };
    use scenario_clock::duck_training::DuckProgress;

    assert_eq!(NesLifeForceCoursePattern::CURRICULUM.len(), 9);
    for (idx, pattern) in NesLifeForceCoursePattern::CURRICULUM.iter().enumerate() {
        assert_eq!(pattern.tier() as usize, idx);
        assert_eq!(
            NesLifeForceCoursePattern::from_tier(idx as u8),
            Some(*pattern)
        );
        assert_eq!(
            CoursePattern::parse_slug(pattern.slug()),
            Some(CoursePattern::NesLifeForce(*pattern))
        );
        assert_eq!(
            CoursePattern::parse_for_task(CreatureTask::NesLifeForce, pattern.slug()),
            Some(CoursePattern::NesLifeForce(*pattern))
        );
    }
    assert_eq!(
        CreatureTask::parse_slug("nes-life-force"),
        Some(CreatureTask::NesLifeForce)
    );
    assert_eq!(
        CreatureTask::parse_slug("salamander"),
        Some(CreatureTask::NesLifeForce)
    );

    // 1P/2P seed distribution across normal stages + deterministic FullSolo / FullCoop.
    assert!(!NesLifeForceCoursePattern::LfFullSolo.start_two_player(1));
    assert!(!NesLifeForceCoursePattern::LfFullSolo.start_two_player(999));
    assert!(NesLifeForceCoursePattern::LfFullCoop.start_two_player(1));
    assert!(NesLifeForceCoursePattern::LfFullCoop.start_two_player(999));
    let mut saw_1p = false;
    let mut saw_2p = false;
    let mut seed_1p = 0_u64;
    let mut seed_2p = 0_u64;
    for s in 0..64_u64 {
        if NesLifeForceCoursePattern::LfStage1.start_two_player(s) {
            if !saw_2p {
                seed_2p = s;
                saw_2p = true;
            }
        } else if !saw_1p {
            seed_1p = s;
            saw_1p = true;
        }
    }
    assert!(saw_1p && saw_2p, "LfStage1 must mix 1P and 2P seeds");

    // 2-stage gauntlet spans stages 1..=5 cleanly.
    let mut gauntlet_stages = [false; 7];
    for s in 0..128_u64 {
        let st = NesLifeForceCoursePattern::LfGauntlet2.start_stage(s);
        assert!((1..=5).contains(&st));
        gauntlet_stages[st as usize] = true;
    }
    assert!(gauntlet_stages[1..=5].iter().all(|&seen| seen));

    // Lossless button mapping check.
    let btn = life_force::controls_to_nes_buttons(LifeForceControls {
        move_x_milli: -600,
        move_y_milli: 800,
        fire: true,
        power_up: true,
    });
    assert!(btn.contains(ControllerButtons::LEFT));
    assert!(btn.contains(ControllerButtons::UP));
    assert!(btn.contains(ControllerButtons::B));
    assert!(btn.contains(ControllerButtons::A));
    assert!(!btn.contains(ControllerButtons::RIGHT));
    assert!(!btn.contains(ControllerButtons::DOWN));

    // Replay validation: 1P requires empty lf_p2_controls, 2P requires matching lf_p2_controls.
    let expected = 4_usize;
    let make_visit = |case: CreatureCase, p2: Vec<LifeForceControls>| {
        let progress = DuckProgress {
            tick: 4,
            outcome: Some(ClockDuckOutcome::Fell),
            ..Default::default()
        };
        Visit {
            case,
            reference: None,
            progress,
            score: Score::of_for_case(progress, case),
            invalid_decisions: 0,
            decision_ticks: spacewars_ai::c3::DECISION_TICKS,
            controls: Vec::new(),
            crow_controls: Vec::new(),
            tank_controls: Vec::new(),
            enemy_tank_controls: Vec::new(),
            spaceling_controls: Vec::new(),
            ship_controls: Vec::new(),
            enemy_ship_controls: Vec::new(),
            contra_controls: Vec::new(),
            smb2_controls: Vec::new(),
            bb_controls: Vec::new(),
            bb_p2_controls: Vec::new(),
            smb3_controls: Vec::new(),
            lf_controls: vec![
                LifeForceControls {
                    move_x_milli: 500,
                    move_y_milli: -250,
                    fire: true,
                    power_up: false,
                };
                expected
            ],
            lf_p2_controls: p2,
            behavior: None,
        }
    };
    let case_1p = CreatureCase::NesLifeForce(NesLifeForceCase::seeded(
        seed_1p,
        NesLifeForceCoursePattern::LfStage1,
        false,
    ));
    let case_2p = CreatureCase::NesLifeForce(NesLifeForceCase::seeded(
        seed_2p,
        NesLifeForceCoursePattern::LfStage1,
        false,
    ));
    let valid_1p = make_visit(case_1p, Vec::new());
    valid_1p.validate_replay().unwrap();
    assert!(
        make_visit(case_1p, vec![LifeForceControls::default(); expected])
            .validate_replay()
            .is_err(),
        "1P visit with populated lf_p2_controls must fail validation"
    );

    let valid_2p = make_visit(
        case_2p,
        vec![
            LifeForceControls {
                move_x_milli: -750,
                move_y_milli: 500,
                fire: false,
                power_up: true,
            };
            expected
        ],
    );
    valid_2p.validate_replay().unwrap();
    assert!(
        make_visit(case_2p, Vec::new()).validate_replay().is_err(),
        "2P visit missing lf_p2_controls must fail validation"
    );

    // Compact base64 roundtrip + corruption checks.
    let json = serde_json::to_string(&valid_2p).unwrap();
    let decoded: Visit = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.lf_controls, valid_2p.lf_controls);
    assert_eq!(decoded.lf_p2_controls, valid_2p.lf_p2_controls);

    let mut bad_len: serde_json::Value = serde_json::from_str(&json).unwrap();
    bad_len["lf_controls"] = serde_json::json!("AAAA"); // 3 bytes (not multiple of 5)
    assert!(serde_json::from_value::<Visit>(bad_len).is_err());

    let mut bad_flags: serde_json::Value = serde_json::from_str(&json).unwrap();
    bad_flags["lf_controls"] = serde_json::json!("AAAAAAQ="); // flags bit 2 set (invalid)
    assert!(serde_json::from_value::<Visit>(bad_flags).is_err());
}

#[test]
fn life_force_terrain_bitmap_powerup_and_boss_hp_decoders() {
    use super::{LifeForceAdapter, life_force};
    use engine_common::{ClockDuckOutcome, NesLifeForceCoursePattern};

    let mut ram = [0_u8; 0x0800];
    // 1. Exact $E3B8 terrain bitmap verification with horizontal scroll & nametable toggle.
    ram[0x00fd] = 16; // scroll_x = 16 px
    ram[0x00fc] = 8; // scroll_y = 8 px
    ram[0x00ff] = 0; // nametable 0
    // Screen pixel (x=24, y=32) -> wx = 40 -> col8 = 5 (byte 0, bit 0x80>>5 = 0x04);
    // wy = 40 -> (40 & 0xF8) >> 1 = 20 -> idx = 20.
    ram[0x0500 + 20] = 0x04;
    assert!(life_force::is_screen_pixel_solid(&ram, 24, 32));
    assert!(!life_force::is_screen_pixel_solid(&ram, 16, 32));
    // Vertical wrap >= 240: screen_y = 236 + scroll_y 8 = 244 -> wy = (244 + 16) & 0xff = 4 -> row 0.
    // Horizontal wrap >= 256: screen_x = 240 + scroll_x 16 = 256 -> nt = 1 -> byte 0x0580.
    ram[0x0500] = 0x80;
    assert!(!life_force::is_screen_pixel_solid(&ram, 240, 236));
    ram[0x0580] = 0x80;
    assert!(life_force::is_screen_pixel_solid(&ram, 240, 236));

    // 2. Power-up slot availability checks ($78 cursor & $88 maxed bitmask).
    ram[0x0078] = 1; // SPEED
    ram[0x0088] = 0x00;
    assert!(life_force::is_power_slot_available(&ram, 0));
    ram[0x0088] = 0x01; // SPEED maxed
    assert!(!life_force::is_power_slot_available(&ram, 0));
    ram[0x0078] = 5; // OPTION
    assert!(life_force::is_power_slot_available(&ram, 0));
    ram[0x0088] = 0x10; // OPTION disabled
    assert!(!life_force::is_power_slot_available(&ram, 0));

    // 3. Boss HP decoders across all 6 stages (Golem, Tetran, Intruder, Cranium, Pharaoh, Zelos).
    // Stage 2 Tetran: 3 layers × 8 + 32 core = 56 HP (requires $0310 != 0 per ROM $D4C9).
    let mut boss_ram = [0_u8; 0x0800];
    boss_ram[0x0030] = 1; // Stage 2
    boss_ram[0x0310] = 0x55; // active sprite ID
    boss_ram[0x0384] = 4; // active combat state
    boss_ram[0x03fb] = 0x2b; // Tetran
    boss_ram[0x04a5] = 3; // 3 shield layers
    boss_ram[0x0450] = 8; // 8 HP on outer shield
    boss_ram[0x0472] = 0x41; // BG-backed shootable core (bit 0 set, bit 7 clear!)
    boss_ram[0x0352] = 128;
    boss_ram[0x0331] = 80;
    let tetran_full = life_force::read_boss_state(&boss_ram).expect("Tetran detected");
    assert_eq!(tetran_full.remaining_hp, 56);
    assert_eq!(tetran_full.max_hp, 56);
    assert!(tetran_full.vulnerable);
    boss_ram[0x04a5] = 0;
    boss_ram[0x0450] = 10;
    let tetran_low = life_force::read_boss_state(&boss_ram).unwrap();
    assert_eq!(tetran_low.remaining_hp, 10);

    // N3: Stage 4 Cranium with `$0310 == 0` skips shot collision at ROM `$D4C9` -> NOT vulnerable.
    let mut cran_ram = [0_u8; 0x0800];
    cran_ram[0x0030] = 3; // Stage 4
    cran_ram[0x0384] = 2;
    cran_ram[0x03fb] = 0x50;
    cran_ram[0x0450] = 40;
    cran_ram[0x0472] = 0x40;
    cran_ram[0x0310] = 0x00;
    let cran_hidden = life_force::read_boss_state(&cran_ram).expect("Cranium detected");
    assert!(
        !cran_hidden.vulnerable,
        "N3: Cranium with $0310==0 must not be vulnerable"
    );
    cran_ram[0x0310] = 0x42;
    let cran_open = life_force::read_boss_state(&cran_ram).unwrap();
    assert!(
        cran_open.vulnerable,
        "N3: Cranium with $0310!=0 must be vulnerable"
    );

    // N1: Stage 6 Zelos spawns hidden 0x66 core BEFORE 0x65 front barrier while $07DF == 0.
    // It must report full undamaged 64/64 HP and vulnerable=false (zero premature damage credit).
    let mut zelos_ram = [0_u8; 0x0800];
    zelos_ram[0x0030] = 5; // Stage 6
    zelos_ram[0x0310 + 1] = 0x61;
    zelos_ram[0x0384 + 1] = 2;
    zelos_ram[0x03fb + 1] = 0x66;
    zelos_ram[0x0450 + 1] = 0xf0;
    let zelos_core_only = life_force::read_boss_state(&zelos_ram).expect("Zelos core-first");
    assert_eq!(
        zelos_core_only.remaining_hp, 64,
        "N1: core-before-front must stay 64/64"
    );
    assert!(!zelos_core_only.vulnerable);

    // Front barrier 0x65 spawns -> Phase 1 (32 HP) -> Phase 2 (0x66, $07DF=2) -> defeated ($07DF=3).
    zelos_ram[0x0310] = 0x60;
    zelos_ram[0x0384] = 2;
    zelos_ram[0x03fb] = 0x65;
    zelos_ram[0x0494] = 0;
    zelos_ram[0x0450] = 0x20;
    zelos_ram[0x0472] = 0x40;
    let zelos_p1 = life_force::read_boss_state(&zelos_ram).unwrap();
    assert_eq!(zelos_p1.remaining_hp, 64);
    assert!(zelos_p1.vulnerable);
    zelos_ram[0x07df] = 2;
    zelos_ram[0x0450 + 1] = 12;
    zelos_ram[0x0472 + 1] = 0x40;
    let zelos_p2 = life_force::read_boss_state(&zelos_ram).unwrap();
    assert_eq!(zelos_p2.remaining_hp, 12);
    assert!(zelos_p2.vulnerable);
    zelos_ram[0x07df] = 3;
    assert!(life_force::read_boss_state(&zelos_ram).is_none());

    // 4. Strict 1-life enforcement (1-Up never masks a later death, P2 death fails 2P co-op,
    //    AND simultaneous death + stage clear ($4E != 0 with $70/$71 == 4) MUST return Fell [B2]).
    let mut sim = [0_u8; 0x0800];
    sim[0x0018] = 5; // gameplay
    sim[0x002c] = 3; // active stage
    sim[0x001d] = 1; // 2P co-op
    sim[0x0030] = 0; // Stage 1
    sim[0x0070] = 3; // P1 active
    sim[0x0071] = 3; // P2 active
    sim[0x0034] = 2; // P1 lives
    sim[0x0035] = 2; // P2 lives
    let mut adapter =
        LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfStage1, 1, true);
    adapter.reset_from_ram_for_test(&sim);
    // P1 collects a 1-Up: lives 2 -> 3.
    sim[0x0034] = 3;
    assert_eq!(adapter.update_from_ram_for_test(&sim, 1).outcome, None);
    // P2 dies (state -> 4 exploding): must immediately end 2P visit with Fell!
    sim[0x0071] = 4;
    assert_eq!(
        adapter.update_from_ram_for_test(&sim, 2).outcome,
        Some(ClockDuckOutcome::Fell)
    );

    // B2: Simultaneous death + clear on both solo P1 and co-op P2 must ALWAYS return Fell,
    // while normal stage-clear fly-out ($70 == 7) returns Exited!
    for (two_p, dying_seat) in [(false, 0_usize), (true, 1_usize)] {
        let mut s_ram = [0_u8; 0x0800];
        s_ram[0x0018] = 5;
        s_ram[0x002c] = 3;
        s_ram[0x001d] = u8::from(two_p);
        s_ram[0x0030] = 5; // Stage 6 escape
        s_ram[0x0070] = 3;
        s_ram[0x0071] = 3;
        s_ram[0x0034] = 2;
        s_ram[0x0035] = 2;
        let mut a =
            LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfStage6, 6, two_p);
        a.reset_from_ram_for_test(&s_ram);
        s_ram[0x004e] = 2; // stage clear triggered on exact same frame
        s_ram[0x0070 + dying_seat] = 4; // exploding!
        assert_eq!(
            a.update_from_ram_for_test(&s_ram, 50).outcome,
            Some(ClockDuckOutcome::Fell),
            "B2: exploding pilot (two_p={two_p}, seat={dying_seat}) on clear frame must be Fell"
        );
    }
    {
        let mut ok_ram = [0_u8; 0x0800];
        ok_ram[0x0018] = 5;
        ok_ram[0x002c] = 3;
        ok_ram[0x0030] = 5;
        ok_ram[0x0070] = 3;
        ok_ram[0x0034] = 2;
        let mut a =
            LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfStage6, 6, false);
        a.reset_from_ram_for_test(&ok_ram);
        ok_ram[0x004e] = 2;
        ok_ram[0x0070] = 7; // normal clear fly-out
        assert_eq!(
            a.update_from_ram_for_test(&ok_ram, 50).outcome,
            Some(ClockDuckOutcome::Exited),
            "B2: healthy fly-out ($70==7) on clear frame must return Exited"
        );
    }

    // 1P loses a life back from 3 -> 2 after 1-Up -> must ALSO end immediately with Fell!
    let mut sim1 = [0_u8; 0x0800];
    sim1[0x0018] = 5;
    sim1[0x002c] = 3;
    sim1[0x0070] = 3;
    sim1[0x0034] = 2;
    let mut adapter1 =
        LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfStage1, 1, false);
    adapter1.reset_from_ram_for_test(&sim1);
    sim1[0x0034] = 3; // 1-Up
    assert_eq!(adapter1.update_from_ram_for_test(&sim1, 1).outcome, None);
    sim1[0x0034] = 2; // Lost a life!
    assert_eq!(
        adapter1.update_from_ram_for_test(&sim1, 2).outcome,
        Some(ClockDuckOutcome::Fell)
    );

    // 5. B1: Pharaoh's 2,449-frame invulnerable intro must NOT time out; once Pharaoh
    //    becomes vulnerable, a subsequent 2,400-tick stall without damage MUST time out.
    {
        let mut ph = [0_u8; 0x0800];
        ph[0x0018] = 5;
        ph[0x002c] = 3;
        ph[0x0030] = 4; // Stage 5
        ph[0x0070] = 3;
        ph[0x0034] = 2;
        ph[0x0063] = 1; // scroll locked on Pharaoh
        ph[0x0310] = 0x70;
        ph[0x0384] = 2;
        ph[0x03fb] = 0x78; // Pharaoh
        ph[0x0450] = 0xf0; // invulnerable intro
        ph[0x0472] = 0xc1;
        let mut ph_adapter =
            LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfStage5, 5, false);
        ph_adapter.reset_from_ram_for_test(&ph);
        for t in 1..=2_500_u64 {
            assert_eq!(
                ph_adapter.update_from_ram_for_test(&ph, t).outcome,
                None,
                "B1: invulnerable Pharaoh intro must not time out at tick {t}"
            );
        }
        // Now Pharaoh opens (HP=48, flags=$41): stalling 2,400 ticks without damage times out!
        ph[0x0450] = 0x30;
        ph[0x0472] = 0x41;
        let mut stalled_tick = None;
        for dt in 1..=2_405_u64 {
            if ph_adapter.update_from_ram_for_test(&ph, 2_500 + dt).outcome
                == Some(ClockDuckOutcome::TimedOut)
            {
                stalled_tick = Some(dt);
                break;
            }
        }
        assert_eq!(
            stalled_tick,
            Some(NesLifeForceCoursePattern::LfStage5.boss_stall_ticks()),
            "B1: genuine stall after Pharaoh becomes vulnerable must time out at boss_stall_ticks"
        );
    }

    // 6. Stage 2 meteor storm scroll lock ($63=1, $64 counting down) must advance progress
    //    without triggering boss stall timeout.
    let mut wave = [0_u8; 0x0800];
    wave[0x0018] = 5;
    wave[0x002c] = 3;
    wave[0x0030] = 1; // Stage 2
    wave[0x0040] = 1; // Vertical
    wave[0x0070] = 3;
    wave[0x0034] = 2;
    wave[0x0063] = 1; // scroll locked
    wave[0x0064] = 0xc0; // meteor shower timer
    let mut wave_adapter =
        LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfStage2, 2, false);
    wave_adapter.reset_from_ram_for_test(&wave);
    let p0 = wave_adapter.update_from_ram_for_test(&wave, 1);
    wave[0x0064] = 0x60;
    let p1 = wave_adapter.update_from_ram_for_test(&wave, 3_000);
    assert_eq!(
        p1.outcome, None,
        "Stage 2 meteor storm must not falsely boss-stall"
    );
    assert!(
        p1.crossing_milli > p0.crossing_milli || p1.crossings > p0.crossings,
        "meteor storm timer progress should advance monotonically"
    );

    // 7. N2: Stage 6 escape progress continues advancing past 8,640 px all the way to 10,370 px.
    {
        let mut s6 = [0_u8; 0x0800];
        s6[0x0018] = 5;
        s6[0x002c] = 3;
        s6[0x0030] = 5; // Stage 6
        s6[0x0040] = 1; // Vertical
        s6[0x0070] = 3;
        s6[0x0034] = 2;
        s6[0x0044] = 0x24; // 8,640 px
        s6[0x0043] = 0x00;
        let mut a6 =
            LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfStage6, 6, false);
        a6.reset_from_ram_for_test(&s6);
        let p_8640 = a6.update_from_ram_for_test(&s6, 100);
        let mut obs_8640 = spacewars_ai::c3::CreatureObservation::default();
        a6.encode_ram_into(
            &s6,
            0,
            100,
            engine_common::brain_controls::LifeForceControls::default(),
            &mut obs_8640,
        )
        .unwrap();
        assert!(
            obs_8640.lf_extras[3] < 0.90,
            "N2: Stage 6 progress must not saturate at 8,640 px (got {})",
            obs_8640.lf_extras[3]
        );
        s6[0x0044] = 0x2b; // 10,370 px ($2B * 240 + $32)
        s6[0x0043] = 0x32;
        let p_end = a6.update_from_ram_for_test(&s6, 200);
        assert!(
            p_end.crossings > p_8640.crossings
                || (p_end.crossings == p_8640.crossings
                    && p_end.crossing_milli > p_8640.crossing_milli),
            "N2: Stage 6 escape must keep earning distance credit up to 10,370 px"
        );
    }

    // 8. N4: Sub-tile scroll-aligned terrain grid matches `$E3B8` across ALL 8×8 scroll phases,
    //    including horizontal (172, 34) @ (228, 190) and vertical (0, 220) @ (232, 170).
    {
        use engine_common::brain_controls::LifeForceControls;
        use spacewars_ai::c3::CreatureObservation;
        let a = LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfStage1, 1, false);
        let mut obs = CreatureObservation::default();

        for (sx, sy, px, py) in [
            (172_u8, 34_u8, 228_u8, 190_u8),
            (0_u8, 220_u8, 232_u8, 170_u8),
        ] {
            let mut tr = [0_u8; 0x0800];
            tr[0x0018] = 5;
            tr[0x002c] = 3;
            tr[0x0070] = 3;
            tr[0x00fd] = sx;
            tr[0x00fc] = sy;
            let wx = u16::from(px) + u16::from(sx);
            let nt = ((wx >> 8) as u8) & 1;
            let col8 = ((wx & 0xff) >> 3) as usize;
            let bit = 0x80_u8 >> (col8 & 7);
            let wy_sum = u16::from(py) + u16::from(sy);
            let wy = if wy_sum >= 240 {
                (wy_sum + 16) & 0xff
            } else {
                wy_sum
            } as usize;
            let idx = ((nt as usize) << 7) | ((wy & 0xf8) >> 1) | (col8 >> 3);
            tr[0x0500 + idx] = bit;
            assert!(life_force::is_screen_pixel_solid(&tr, px, py));

            tr[0x0350] = px;
            tr[0x032f] = py;
            a.encode_ram_into(&tr, 0, 10, LifeForceControls::default(), &mut obs)
                .unwrap();
            assert!(
                obs.geometry.nearest[0] > 0.5 && obs.geometry.nearest[1] < 1e-5,
                "N4: solid pixel ({px},{py}) at scroll ({sx},{sy}) must report 0 nearest dist, got {:?}",
                obs.geometry.nearest
            );
        }

        for rem_x in 0..8_u8 {
            for rem_y in 0..8_u8 {
                let mut tr = [0_u8; 0x0800];
                tr[0x0018] = 5;
                tr[0x002c] = 3;
                tr[0x0070] = 3;
                tr[0x00fd] = rem_x;
                tr[0x00fc] = rem_y;
                let (px, py) = (128_u8, 100_u8);
                let wx = u16::from(px) + u16::from(rem_x);
                let col8 = ((wx & 0xff) >> 3) as usize;
                let bit = 0x80_u8 >> (col8 & 7);
                let wy = (u16::from(py) + u16::from(rem_y)) as usize;
                let idx = ((wy & 0xf8) >> 1) | (col8 >> 3);
                tr[0x0500 + idx] = bit;
                tr[0x0350] = px;
                tr[0x032f] = py;
                a.encode_ram_into(&tr, 0, 10, LifeForceControls::default(), &mut obs)
                    .unwrap();
                assert!(
                    obs.geometry.nearest[0] > 0.5 && obs.geometry.nearest[1] < 1e-5,
                    "N4: phase ({rem_x},{rem_y}) must align with $E3B8, got {:?}",
                    obs.geometry.nearest
                );
            }
        }
    }

    // 9. N7 + Q1: Exact 4-slot prev_controls (`move_x, move_y, fire, power_up`), ROM `$C5B2`
    //    speed `75 + 15 * speed_lvl`, and tier-invariant `remaining_seconds` (`self_goal[16]`).
    {
        use engine_common::brain_controls::LifeForceControls;
        use engine_rapier::world::polar::policy::SPEED_SCALE;
        use spacewars_ai::c3::CreatureObservation;

        let mut tr = [0_u8; 0x0800];
        tr[0x0018] = 5;
        tr[0x002c] = 3;
        tr[0x0070] = 3;
        tr[0x0350] = 64;
        tr[0x032f] = 120;
        tr[0x0044] = 4; // 1,024 px into Stage 1
        let a_stage =
            LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfStage1, 1, false);
        let a_gauntlet =
            LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfGauntlet2, 1, false);
        let a_full =
            LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfFullCoop, 1, true);

        let up_ctrl = LifeForceControls {
            move_x_milli: -500,
            move_y_milli: 1000,
            fire: true,
            power_up: false,
        };
        let mut obs_s = CreatureObservation::default();
        let mut obs_g = CreatureObservation::default();
        let mut obs_f = CreatureObservation::default();
        a_stage
            .encode_ram_into(&tr, 0, 10, up_ctrl, &mut obs_s)
            .unwrap();
        a_gauntlet
            .encode_ram_into(&tr, 0, 5_000, up_ctrl, &mut obs_g)
            .unwrap();
        a_full
            .encode_ram_into(&tr, 0, 40_000, up_ctrl, &mut obs_f)
            .unwrap();
        assert_eq!(
            obs_s.self_goal[16], obs_g.self_goal[16],
            "Q1: Stage1 vs Gauntlet2 must produce identical remaining_seconds"
        );
        assert_eq!(
            obs_s.self_goal[16], obs_f.self_goal[16],
            "Q1: Stage1 vs FullCoop must produce identical remaining_seconds"
        );
        assert!((obs_s.self_goal[27] - (-0.5)).abs() < 1e-5);
        assert!(
            (obs_s.self_goal[28] - 1.0).abs() < 1e-5,
            "N7: Up must be +1.0"
        );
        assert_eq!(obs_s.self_goal[29], 1.0, "N7: fire must be self_goal[29]");
        assert_eq!(
            obs_s.self_goal[30], 0.0,
            "N7: power_up must be self_goal[30]"
        );

        let speed_norm = SPEED_SCALE * life_force::LIFE_FORCE_BODY_LENGTH_PX;
        for (lvl, expected_px_s) in [(0_u8, 75.0_f32), (5, 150.0), (10, 225.0)] {
            tr[0x0080] = lvl;
            a_stage
                .encode_ram_into(&tr, 0, 10, LifeForceControls::default(), &mut obs_s)
                .unwrap();
            assert!(
                (obs_s.self_goal[22] * speed_norm - expected_px_s).abs() < 1e-3,
                "N7: speed level {lvl} must encode {expected_px_s} px/s, got {}",
                obs_s.self_goal[22] * speed_norm
            );
        }

        // 10. C3 v6 (#1196) spatial hazard channel & 288 px viewport horizon + #1190 case capping:
        tr[0x001d] = 1; // 2P co-op
        tr[0x0071] = 3; // P2 active
        tr[0x0351] = 136; // +72 px right of P1 (64) -> partner_dx = 72 / 288 = 0.25
        tr[0x0330] = 120;
        // Add a live enemy ahead of P1 at (128, 120) so hazard_cells stamps it.
        tr[0x0384] = 1;
        tr[0x0310] = 0x20;
        tr[0x03fb] = 0x05; // hostile enemy
        tr[0x0352] = 128;
        tr[0x0331] = 120;
        tr[0x0450] = 2;
        tr[0x0472] = 0x00;
        a_stage
            .encode_ram_into(&tr, 0, 10, LifeForceControls::default(), &mut obs_s)
            .unwrap();
        assert!(
            obs_s.geometry.hazard_cells.iter().any(|&v| v > 0.0),
            "C3 v6: Life Force hostile enemies must stamp into spatial hazard_cells"
        );
        assert!(
            (obs_s.lf_extras[16] - (72.0 / super::polar::NES_SENSOR_RANGE_PX)).abs() < 1e-4,
            "C3 v6: partner_dx must normalize by NES_SENSOR_RANGE_PX (288 px), got {}",
            obs_s.lf_extras[16]
        );
        assert_eq!(
            crate::creature_task::effective_curriculum_cases(
                engine_common::CreatureTask::NesLifeForce,
                0,
                6
            ),
            2
        );
        assert_eq!(
            crate::creature_task::effective_curriculum_cases(
                engine_common::CreatureTask::NesLifeForce,
                1,
                6
            ),
            3
        );
        assert_eq!(
            crate::creature_task::effective_curriculum_cases(
                engine_common::CreatureTask::NesLifeForce,
                6,
                6
            ),
            6
        );
        assert_eq!(
            crate::creature_task::effective_curriculum_cases(
                engine_common::CreatureTask::NesLifeForce,
                8,
                6
            ),
            6
        );
    }
}

#[test]
#[ignore = "requires user-supplied local US NTSC Life Force ROM"]
fn life_force_real_rom_all_stages_coop_terrain_boss_and_trainer_roundtrip() {
    use super::{LifeForceAdapter, NesGameAdapter, NesLifeForceCase, life_force};
    use crate::trainer::{Trainer, TrainerConfig};
    use engine_common::{
        CoursePattern, CreatureTask, NesLifeForceCoursePattern,
        brain_controls::{BrainBinding, LifeForceControls},
    };
    use engine_nes::{AudioOutput, FrameInput, MachineConfig, NesMachine};
    use spacewars_ai::c3::{C3Genome, CreatureObservation};

    let image = life_force::resolve_rom()
        .expect("local US NTSC Life Force ROM required for ignored integration test");
    assert!(life_force::is_life_force_cartridge(&image, None));

    // 1. Verify ALL 6 stages × 1P & 2P × both timing variants (24 boots total) land on
    //    exact stage ID, H/V orientation, player mode, active state, and finite observations!
    for stage in 1..=6_u8 {
        let pattern = NesLifeForceCoursePattern::from_tier(stage - 1).unwrap();
        for two_player in [false, true] {
            for variant in [0_u8, 1_u8] {
                let mut machine = NesMachine::power_on(
                    (*image).clone(),
                    MachineConfig {
                        video: VideoOutput::Disabled,
                        audio: AudioOutput::Disabled,
                        ..MachineConfig::default()
                    },
                );
                let mut adapter = LifeForceAdapter::new_for_stage_test(pattern, stage, two_player);
                adapter
                    .boot_to_gameplay(&mut machine, 1, variant)
                    .unwrap_or_else(|e| {
                        panic!("stage {stage} two_player={two_player} variant={variant} boot failed: {e}")
                    });
                adapter.reset_episode_tracker(&machine);
                let ram = machine.bus().ram();
                assert_eq!(ram[0x0030], stage - 1, "stage {stage} ID mismatch");
                assert_eq!(
                    ram[0x0040],
                    (stage - 1) & 1,
                    "stage {stage} H/V orientation mismatch"
                );
                assert_eq!(ram[0x001d] != 0, two_player, "stage {stage} 1P/2P mismatch");
                assert_eq!(ram[0x0070], 3, "stage {stage} P1 must be active");
                if two_player {
                    assert_eq!(ram[0x0071], 3, "stage {stage} P2 must be active");
                }
                assert_eq!(ram[0x07ef], 0, "Konami code must stay disabled");

                let mut obs = CreatureObservation::default();
                adapter
                    .observe_seat_into(&machine, 0, 0, adapter.default_action(), &mut obs)
                    .unwrap();
                assert!(obs.self_goal.iter().all(|v| v.is_finite()));
                assert!(obs.lf_extras.iter().all(|v| v.is_finite()));
                assert_eq!(obs.lf_extras[0], f32::from((stage - 1) & 1));
                assert_eq!(obs.lf_extras[15], if two_player { 1.0 } else { 0.0 });
                if two_player {
                    let mut obs2 = CreatureObservation::default();
                    adapter
                        .observe_seat_into(&machine, 1, 0, adapter.default_action(), &mut obs2)
                        .unwrap();
                    assert!(obs2.self_goal.iter().all(|v| v.is_finite()));
                    assert_eq!(obs2.lf_extras[15], 1.0);
                }
            }
        }
    }

    // 2. Verify live scrolling, terrain bitmap ($0500..$05FF), and power-up bar purchase on Stage 1.
    {
        let case = NesLifeForceCase::seeded(1, NesLifeForceCoursePattern::LfStage1, false);
        let mut ep = NesEpisode::new_life_force_with_rom(
            case,
            EpisodeDriver::Scripted,
            VideoOutput::Disabled,
            Arc::clone(&image),
        )
        .unwrap();
        let start_scroll = life_force::stage_scroll_px(ep.machine().bus().ram());
        let mut saw_solid_terrain = false;
        let mut saw_enemies = false;
        let mut obs = CreatureObservation::default();
        // Stage 1 opens in starfield space for ~3 screens (~768 px / ~1500 frames) before entering the cavern.
        for _ in 0..2_400 {
            let p =
                ep.step_headless_action(CreatureAction::LifeForce(LifeForceControls::default()));
            ep.observation_into(&mut obs).unwrap();
            if obs.geometry.cells.iter().any(|c| c[0] > 0.0) {
                saw_solid_terrain = true;
            }
            if obs.objects.iter().any(|row| row[0] > 0.5) {
                saw_enemies = true;
            }
            if saw_solid_terrain && saw_enemies {
                break;
            }
            if p.outcome.is_some() {
                break;
            }
        }
        let end_scroll = life_force::stage_scroll_px(ep.machine().bus().ram());
        // Also check Stage 4 (Vertical Cellular Stage), whose terrain walls begin at scroll page 3 (~720 px).
        let mut ep4 = NesEpisode::new_life_force_with_rom(
            NesLifeForceCase::seeded(0, NesLifeForceCoursePattern::LfStage4, false),
            EpisodeDriver::Scripted,
            VideoOutput::Disabled,
            Arc::clone(&image),
        )
        .unwrap();
        let mut obs4 = CreatureObservation::default();
        let mut saw_s4_terrain = false;
        for _ in 0..2_400 {
            let p =
                ep4.step_headless_action(CreatureAction::LifeForce(LifeForceControls::default()));
            ep4.observation_into(&mut obs4).unwrap();
            if obs4.geometry.cells.iter().any(|c| c[0] > 0.0) {
                saw_s4_terrain = true;
                break;
            }
            if p.outcome.is_some() {
                break;
            }
        }
        assert!(
            end_scroll > start_scroll + 60,
            "Stage 1 must autoscroll forward ({start_scroll} -> {end_scroll})"
        );
        assert!(
            saw_enemies,
            "Stage 1 enemies/capsules must populate polar object rows"
        );
        assert!(
            saw_solid_terrain && saw_s4_terrain,
            "Both Stage 1 (H) and Stage 4 (V) live $0500 terrain bitmaps must populate polar occupancy cells"
        );

        // Give P1 highlighted SPEED cursor ($78 = 1) and press A to verify live power-up purchase.
        ep.machine_mut().bus_mut().ram_mut()[0x0078] = 1;
        let prev_speed = ep.machine().bus().ram()[0x0080];
        let mut manual_ep = NesEpisode::new_life_force_with_rom(
            NesLifeForceCase::seeded(0, NesLifeForceCoursePattern::LfStage1, false),
            EpisodeDriver::External,
            VideoOutput::Disabled,
            Arc::clone(&image),
        )
        .unwrap();
        manual_ep.machine_mut().bus_mut().ram_mut()[0x0078] = 1;
        let base_speed = manual_ep.machine().bus().ram()[0x0080];
        manual_ep.step_headless_action(CreatureAction::LifeForce(LifeForceControls {
            power_up: false,
            ..Default::default()
        }));
        manual_ep.step_headless_action(CreatureAction::LifeForce(LifeForceControls {
            power_up: true,
            ..Default::default()
        }));
        manual_ep.step_headless_action(CreatureAction::LifeForce(LifeForceControls {
            power_up: false,
            ..Default::default()
        }));
        let bought_speed = manual_ep.machine().bus().ram()[0x0080];
        assert!(
            bought_speed == base_speed + 1,
            "pressing A with SPEED highlighted must upgrade $0080 ({base_speed} -> {bought_speed}; scripted={prev_speed})"
        );
    }

    // 3. Verify Stage 1 -> Stage 2 multi-stage clear transition on LfGauntlet2 preserves
    //    upgraded power-ups without triggering a false death!
    {
        let mut machine = NesMachine::power_on(
            (*image).clone(),
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );
        let mut adapter =
            LifeForceAdapter::new_for_stage_test(NesLifeForceCoursePattern::LfGauntlet2, 1, false);
        adapter.boot_to_gameplay(&mut machine, 1, 0).unwrap();
        adapter.reset_episode_tracker(&machine);
        // Grant Ripple ($76=1) + Speed 2 ($80=2) and trigger native Stage Clear ($4E=1).
        {
            let ram = machine.bus_mut().ram_mut();
            ram[0x0076] = 1;
            ram[0x0080] = 2;
            ram[0x004e] = 1;
        }
        let mut reached_stage2 = false;
        for tick in 1..=600_u64 {
            machine
                .run_frame_headless(FrameInput::new(
                    10_000 + tick,
                    [ControllerButtons::NONE, ControllerButtons::NONE],
                ))
                .unwrap();
            let p = adapter.update_after_step(&machine, tick, adapter.default_action());
            assert_eq!(
                p.outcome, None,
                "Stage 1->2 transition on LfGauntlet2 must not fail or exit early at tick {tick}"
            );
            let ram = machine.bus().ram();
            if ram[0x0030] == 1 && ram[0x002c] == 3 && ram[0x0070] == 3 && ram[0x004e] == 0 {
                assert_eq!(ram[0x0040], 1, "Stage 2 must switch to Vertical ($40=1)");
                assert_eq!(ram[0x0076], 1, "Ripple weapon must carry over to Stage 2");
                assert_eq!(ram[0x0080], 2, "Speed upgrade must carry over to Stage 2");
                reached_stage2 = true;
                break;
            }
        }
        assert!(
            reached_stage2,
            "LfGauntlet2 must transition cleanly from Stage 1 to Stage 2"
        );
    }

    // 4. Verify 2-generation Trainer::new -> Trainer::resume + replay validation + held-out eval.
    {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = TrainerConfig::nes_life_force(None);
        cfg.population = 4;
        cfg.islands = 1;
        cfg.cases_per_generation = 1;
        cfg.generations = 2;
        cfg.workers = 1;
        let mut trainer = Trainer::new(cfg, dir.path().to_path_buf()).unwrap();
        let gen1 = trainer.run_generation().unwrap();
        assert_eq!(gen1.generation, 1);
        gen1.best.validate_replay().unwrap();
        drop(trainer);

        let mut resumed = Trainer::resume(dir.path().to_path_buf()).unwrap();
        let gen2 = resumed.run_generation().unwrap();
        assert_eq!(gen2.generation, 2);
        gen2.best.validate_replay().unwrap();

        let genome = C3Genome::random_for_binding(77, 0, BrainBinding::life_force());
        let report = crate::duck_recipe::evaluate_held_out_for_task_with_rom(
            CreatureTask::NesLifeForce,
            &genome,
            11,
            1,
            Some(CoursePattern::NesLifeForce(
                NesLifeForceCoursePattern::LfStage1,
            )),
            None,
            Some(Arc::clone(&image)),
        )
        .expect("evaluate_held_out_for_task_with_rom for Life Force");
        assert_eq!(report.candidate.episodes, 2);
        assert_eq!(report.scripted.episodes, 2);
        assert_eq!(report.random.episodes, 2);
    }
}

#[test]
fn nes_polar_prioritizes_hazards_stamps_spatial_channel_uses_viewport_horizon_and_tight_wedges() {
    use super::polar::{
        MAX_TILE_GRID_ROWS, NES_SENSOR_RANGE_PX, NesObject, NesSelfState, TileGrid,
        encode_tile_grid_observation,
    };
    use engine_common::brain_controls::CreatureControls;
    use engine_core::Vec2;
    use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind, POLAR_CELL_COUNT};

    // Build a 16-tile-wide corridor with a solid wall at x=176..192 px (11 tiles ahead,
    // inside the 256 px NES screen) and a 1-tile open corridor along y=48..64 px flanked
    // by floor (y=32..48) and ceiling (y=64..80) at x=96..112 px.
    let mut solid_rows = [0_u64; MAX_TILE_GRID_ROWS];
    solid_rows[2] |= 1_u64 << 6; // floor at x=96..112, y=32..48
    solid_rows[4] |= 1_u64 << 6; // ceiling at x=96..112, y=64..80 (1-tile gap at row 3!)
    solid_rows[3] |= 1_u64 << 11; // far wall at x=176..192, y=48..64 (168 px ahead of origin x=8)
    let grid = TileGrid {
        origin_x: 0.0,
        origin_y: 0.0,
        tile_size: 16.0,
        cols: 16,
        rows: 8,
        solid_rows,
    };

    // Pack 40 nearby ClockEntrance coins plus 2 farther OtherSolid hazards (including a
    // tiny 4 px Contra-sized bullet at 150 px ahead). Hazards must outrank coins in
    // `objects[0..32]` AND stamp into `geometry.hazard_cells`.
    let mut objects = Vec::with_capacity(42);
    for i in 0..40 {
        objects.push(NesObject {
            kind: ObjectKind::ClockEntrance,
            position: Vec2::new(20.0 + i as f32 * 2.0, 56.0),
            velocity: Vec2::ZERO,
            radius: 6.0,
            hazard_radius: 0.0,
            hazard_enabled: false,
            active_frame: false,
        });
    }
    objects.push(NesObject {
        kind: ObjectKind::OtherSolid,
        position: Vec2::new(158.0, 56.0), // 150 px ahead, tiny 4 px bullet
        velocity: Vec2::new(-120.0, 0.0),
        radius: 4.0,
        hazard_radius: 4.0,
        hazard_enabled: true,
        active_frame: false,
    });
    objects.push(NesObject {
        kind: ObjectKind::OtherSolid,
        position: Vec2::new(208.0, 56.0), // 200 px ahead, Goomba-sized hazard
        velocity: Vec2::new(-30.0, 0.0),
        radius: 8.0,
        hazard_radius: 10.0,
        hazard_enabled: true,
        active_frame: false,
    });

    let state = NesSelfState {
        origin: Vec2::new(8.0, 56.0),
        velocity: Vec2::ZERO,
        goal: Vec2::new(240.0, 56.0),
        goal_velocity: Vec2::ZERO,
        gravity: Vec2::new(0.0, -512.0),
        remaining_seconds: 100.0,
        health_fraction: 1.0,
        grounded: true,
        energy_fraction: 1.0,
        body_length: 24.0,
        sensor_range: NES_SENSOR_RANGE_PX,
        width: 14.0,
        height: 24.0,
        top_speed: 150.0,
        jump_height: 68.0,
        can_run: true,
        can_dive: true,
        prev_controls: CreatureControls::default(),
    };

    let mut obs = CreatureObservation::default();
    encode_tile_grid_observation(&state, &grid, &objects, &mut obs).unwrap();

    // 1. Both hazards must occupy slots 0 and 1 ahead of all 40 closer coins.
    const HAZARD_ENABLED_COL: usize = 1 + ObjectKind::ClockExit as usize + 9;
    assert!(
        obs.objects[0][HAZARD_ENABLED_COL] > 0.5 && obs.objects[1][HAZARD_ENABLED_COL] > 0.5,
        "active hazards must sort ahead of passive coins even when >32 objects exist"
    );

    // 2. Both hazards (including the 4 px bullet at 150 px) must stamp into hazard_cells.
    assert_eq!(obs.geometry.hazard_cells.len(), POLAR_CELL_COUNT);
    assert!(
        obs.geometry
            .hazard_cells
            .iter()
            .all(|&v| (0.0..=1.0).contains(&v)),
        "hazard_cells must stay normalized in [0, 1]"
    );
    // Sector 0 (+x): bullet at 150/288 = 0.521 -> band 17 (edges 0.447..0.520) / band 18 (0.520..0.600).
    let bullet_band_hit = (16..=19).any(|b| obs.geometry.hazard_cells[b * 64] > 0.0);
    assert!(
        bullet_band_hit,
        "4 px bullet at 150 px must stamp into its outer polar hazard band without vanishing"
    );

    // 3. Viewport horizon (288 px) activates CNN radial bin 2 (bands 16..22) for on-screen tiles!
    let far_wall_in_bin2 = (16..23).any(|b| obs.geometry.cells[b * 64][0] > 0.0);
    assert!(
        far_wall_in_bin2,
        "on-screen wall at 168 px ahead must reach bands 16..22 (CNN radial bin 2)"
    );

    // 4. Tight wedge AABBs must keep the 1-tile open corridor at x=96..112 (r=88..104 px ->
    //    normalized 0.306..0.361 -> band 14..15, sector 0) clear of tangential floor/ceiling overlap!
    let corridor_band = 14; // normalized edges 10/37.5=0.267 .. 12/37.5=0.320 (76.8..92.2 px)
    let corridor_cell = obs.geometry.cells[corridor_band * 64];
    assert_eq!(
        corridor_cell[0], 0.0,
        "open 1-tile corridor center must have zero sampled occupancy"
    );
    assert!(
        corridor_cell[1] < 0.75,
        "tight wedge AABBs must not tangentially balloon floor/ceiling shut across 1-tile gap: got {:?}",
        corridor_cell
    );

    // 5. Hazard past index 64 (B1): 64 coins followed by a bullet at index 64 must still
    //    rank slot 0 in `objects` and stamp into `hazard_cells`.
    let mut crowd = Vec::with_capacity(65);
    for i in 0..64 {
        crowd.push(NesObject {
            kind: ObjectKind::ClockEntrance,
            position: Vec2::new(20.0 + i as f32 * 2.0, 56.0),
            velocity: Vec2::ZERO,
            radius: 6.0,
            hazard_radius: 0.0,
            hazard_enabled: false,
            active_frame: false,
        });
    }
    crowd.push(NesObject {
        kind: ObjectKind::Sun,
        position: Vec2::new(108.0, 56.0),
        velocity: Vec2::new(-90.0, 0.0),
        radius: 4.0,
        hazard_radius: 4.0,
        hazard_enabled: true,
        active_frame: false,
    });
    encode_tile_grid_observation(&state, &grid, &crowd, &mut obs).unwrap();
    assert!(
        obs.objects[0][HAZARD_ENABLED_COL] > 0.5,
        "hazard at candidate index 64 must beat all 64 preceding coins into slot 0"
    );
    assert!(
        obs.geometry.hazard_cells.iter().any(|&h| h > 0.0),
        "hazard at candidate index 64 must stamp into hazard_cells"
    );

    // 6. Exact axis-aligned boundary-touching parity between box and tile encoders (N2):
    //    tile spanning X 96..112, Y 80..96 with observer at (64, 96).
    let mut touch_rows = [0_u64; MAX_TILE_GRID_ROWS];
    touch_rows[5] |= 1_u64 << 6; // X [96..112], Y [80..96]
    let touch_grid = TileGrid {
        origin_x: 0.0,
        origin_y: 0.0,
        tile_size: 16.0,
        cols: 16,
        rows: 10,
        solid_rows: touch_rows,
    };
    let touch_box = super::polar::SolidBox {
        min_x: 96.0,
        min_y: 80.0,
        max_x: 112.0,
        max_y: 96.0,
        vx: 0.0,
        vy: 0.0,
    };
    let touch_state = NesSelfState {
        origin: Vec2::new(64.0, 96.0),
        ..state
    };
    let mut obs_box = CreatureObservation::default();
    let mut obs_tile = CreatureObservation::default();
    super::polar::encode_observation(&touch_state, &[touch_box], &[], &mut obs_box).unwrap();
    encode_tile_grid_observation(&touch_state, &touch_grid, &[], &mut obs_tile).unwrap();
    assert_eq!(
        obs_box.geometry.cells, obs_tile.geometry.cells,
        "touching tile boundary at observer Y=96 must match between box and tile encoders"
    );
    assert_eq!(obs_box.geometry.rays, obs_tile.geometry.rays);
}

#[test]
fn smb2_and_smb3_adapters_preserve_hazards_under_tile_crowding_and_smb3_vertical_covers_all_16_cols()
 {
    use engine_common::brain_controls::{Smb2Controls, Smb3Controls};
    use engine_nes::{MachineConfig, NesMachine};
    use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind};

    const HAZARD_ENABLED_COL: usize = 1 + ObjectKind::ClockExit as usize + 9;

    // 1. SMB2: 32 closer pullable grass tiles + 1 farther spike hazard tile -> hazard must survive!
    {
        let mut ram = [0_u8; 0x800];
        let mut prg_ram = [0_u8; 0x2000];
        // Horizontal area (`$00EC = 1`), player at screen (32, 160), camera at (0, 0).
        ram[0x00ec] = 1;
        ram[0x0028] = 32;
        ram[0x0032] = 160;
        ram[0x0428] = 32;
        ram[0x042b] = 160;
        // Fill 32 pullable grass tiles (`0x44`) close to Mario plus 1 spike hazard (`0x1A`) farther out.
        for r in 8..12 {
            for c in 0..8 {
                prg_ram[r * 16 + c] = 0x44;
            }
        }
        prg_ram[10 * 16 + 12] = 0x1a; // spike hazard at col 12, row 10

        let adapter = smb2::Smb2Adapter::new(engine_common::NesSmb2CoursePattern::Smb2_1_1);
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&ram, &prg_ram, 10, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.objects[0][0] > 0.5 && obs.objects[0][HAZARD_ENABLED_COL] > 0.5,
            "SMB2 tile hazard must beat 32 closer pullable grass tiles into slot 0"
        );
        assert!(
            obs.geometry.hazard_cells.iter().any(|&h| h > 0.0),
            "SMB2 tile hazard must stamp into hazard_cells under 32 pullable tiles"
        );
    }

    // 2. SMB3: 64 coins + 1 enemy projectile, AND vertical-stage full 16-column coverage.
    {
        let mut rom = vec![0_u8; 16 + 256 * 1024 + 128 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 16; // 256 KiB PRG
        rom[5] = 16; // 128 KiB CHR
        rom[6] = 0x40; // Mapper 4 (MMC3)
        let mut machine = NesMachine::from_ines(&rom, MachineConfig::default()).unwrap();
        // Enable MMC3 PRG-RAM reads and writes ($A001 bit 7 = 1, bit 6 = 0).
        machine.bus_mut().cartridge_mut().cpu_write(0xa001, 0x80);
        let write_wram = |machine: &mut NesMachine, offset: usize, value: u8| {
            machine
                .bus_mut()
                .cartridge_mut()
                .cpu_write(0x6000 + offset as u16, value);
        };

        // Set tile solidity thresholds (`$7E94` = PRG-RAM 0x1E94): only quadrant 2 (`0x80..=0xBF`) solid.
        for q in 0..4 {
            let thresh = if q == 2 { 0x80 } else { 0xff };
            write_wram(&mut machine, 0x1e94 + q, thresh);
            write_wram(&mut machine, 0x1e94 + 4 + q, thresh);
        }
        // Place 64 coins (`0x40`) in an 8×8 block around Mario (cols 2..10, rows 3..11).
        for row in 3..11 {
            for col in 2..10 {
                write_wram(&mut machine, row * 16 + col, 0x40);
            }
        }
        // SpecialObj slot 0 active (`$7FC6` = PRG-RAM 0x1FC6) with damaging ID `0x05`, Y_hi = 0.
        write_wram(&mut machine, 0x1fc6, 0x05);
        write_wram(&mut machine, 0x1fd5, 0x00);

        {
            let ram = machine.bus_mut().ram_mut();
            // Horizontal stage (`$03EF = 0`): small Mario at (96, 96) -> center (104, 120 Y-down).
            ram[0x03ef] = 0;
            ram[0x0090] = 96;
            ram[0x00a2] = 96;
            // Enemy projectile in SpecialObj slot 0 (`$05C9` X_lo = 136, `$05BF` Y_lo = 116).
            ram[0x05c9] = 136;
            ram[0x05bf] = 116;
        }
        let mut obs = CreatureObservation::default();
        super::smb3::build_smb3_observation(&machine, Smb3Controls::default(), &mut obs).unwrap();
        assert!(
            obs.objects[0][0] > 0.5 && obs.objects[0][HAZARD_ENABLED_COL] > 0.5,
            "SMB3 enemy projectile must beat 64 coins into slot 0"
        );
        assert!(
            obs.geometry.hazard_cells.iter().any(|&h| h > 0.0),
            "SMB3 enemy projectile must stamp into hazard_cells even with 64 coins"
        );

        // Vertical stage (`$03EF = 1`): Mario near left, middle, and right must see solid walls
        // at both col 0 and col 15 (full 16-column vertical viewport).
        for off in 0..0x0f0 {
            write_wram(&mut machine, off, 0);
        }
        write_wram(&mut machine, 0x1fc6, 0);
        // Vertical stage screen 0, row 7 (`112..128` Y-down): left wall at col 0, right wall at col 15.
        write_wram(&mut machine, 7 * 16 + 0, 0x80);
        write_wram(&mut machine, 7 * 16 + 15, 0x80);
        for mario_x in [32_u8, 96_u8, 208_u8] {
            let ram = machine.bus_mut().ram_mut();
            ram[0x03ef] = 1;
            ram[0x0090] = mario_x;
            ram[0x00a2] = 96; // small Mario center Y_down = 120 (exact middle of row 7)
            super::smb3::build_smb3_observation(&machine, Smb3Controls::default(), &mut obs)
                .unwrap();
            assert!(
                obs.geometry.rays[0][0] > 0.5,
                "vertical stage from mario_x={mario_x} must see right wall at col 15 (+x ray)"
            );
            assert!(
                obs.geometry.rays[64][0] > 0.5,
                "vertical stage from mario_x={mario_x} must see left wall at col 0 (-x ray)"
            );
        }
    }
}

#[test]
#[ignore = "requires local NTSC SMB1 ROM (SPACEWARS_NES_SMB_ROM or roms/smb.nes)"]
fn smb_real_rom_exit_pipes_sense_script_and_score_end_to_end() {
    use super::NesGameAdapter;
    use super::polar::NES_SENSOR_RANGE_PX;
    use engine_nes::{
        AudioOutput, ControllerButtons, FrameInput, MachineConfig, NesMachine, VideoOutput,
    };

    let rom = smb::resolve_rom().expect("local smb.nes required");
    let make_machine = || {
        NesMachine::power_on(
            (*rom).clone(),
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        )
    };
    let step_btn = |m: &mut NesMachine, seq: &mut u64, btn: ControllerButtons| {
        m.run_frame_with_input(FrameInput::new(*seq, [btn, ControllerButtons::NONE]))
            .unwrap();
        *seq += 1;
    };
    let scroll_to = |m: &mut NesMachine, seq: &mut u64, target_cam_x: u16| {
        for _ in 0..4000 {
            let cam_x = {
                let ram = m.bus().ram();
                (u16::from(ram[0x071a]) << 8) | u16::from(ram[0x071c])
            };
            if cam_x >= target_cam_x {
                break;
            }
            {
                let ram = m.bus_mut().ram_mut();
                ram[0x079e] = 20;
                ram[0x00b5] = 0;
                ram[0x00ce] = 224;
                ram[0x009f] = 0;
                ram[0x001d] = 0;
                for s in 0..5 {
                    if ram[0x0016 + s] != 0x32 {
                        ram[0x000f + s] = 0;
                    }
                }
                let next = cam_x.saturating_add(128);
                ram[0x006d] = (next >> 8) as u8;
                ram[0x0086] = (next & 0xff) as u8;
                ram[0x0057] = 0x20;
            }
            step_btn(m, seq, ControllerButtons::RIGHT);
        }
    };

    // 1. World 1-2 (Small and Big Mario): verify live `0x1F` sensing, `tick_sample` goal
    // parity, pipe-top goal pointing left+down, scripted entry without jumping over the pipe,
    // pipe-top clamp parity, and monotonic exit-room scoring to flagpole clear.
    for (label, player_status) in [("1-2 small", 0_u8), ("1-2 big", 1_u8)] {
        let mut m = make_machine();
        let mut adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_2);
        adapter.boot_to_gameplay(&mut m, 1, 0).unwrap();
        adapter.reset_episode_tracker(&m);
        let mut seq = m.last_applied_input().sequence_id + 1;
        scroll_to(&mut m, &mut seq, 2544);
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x0756] = player_status;
            ram[0x006d] = (2608 >> 8) as u8;
            ram[0x0086] = (2608 & 0xff) as u8;
            ram[0x00b5] = 1;
            ram[0x00ce] = 128;
            ram[0x0057] = 0;
            ram[0x009f] = 0;
            ram[0x001d] = 0;
        }
        step_btn(&mut m, &mut seq, ControllerButtons::NONE);

        // Floor observation sees `ClockExit` at col 166 r07 (2664, 88) and matches `tick_sample`.
        let mut obs = CreatureObservation::default();
        adapter
            .observe_into(&m, 10, CreatureAction::default(), &mut obs)
            .unwrap();
        assert!(
            obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5),
            "{label}: live 1-2 exit pipe must emit ClockExit"
        );
        let sample = adapter.tick_sample(&m).unwrap();
        let obs_goal_dx = obs.self_goal[0] * NES_SENSOR_RANGE_PX;
        let obs_goal_dy = obs.self_goal[1] * NES_SENSOR_RANGE_PX;
        assert!(
            ((sample.goal.x - sample.position.x) - obs_goal_dx).abs() < 0.5
                && ((sample.goal.y - sample.position.y) - obs_goal_dy).abs() < 0.5,
            "{label}: tick_sample goal delta must match observation self_goal"
        );

        // Pipe-top observation (against vertical shaft at x=2674, y=96): goal points LEFT & DOWN.
        let mut m_top = m.clone();
        let mut seq_top = seq;
        {
            let ram = m_top.bus_mut().ram_mut();
            ram[0x006d] = (2674 >> 8) as u8;
            ram[0x0086] = (2674 & 0xff) as u8;
            ram[0x00ce] = 96;
            ram[0x001d] = 0;
        }
        let mut obs_top = CreatureObservation::default();
        adapter
            .observe_into(&m_top, 11, CreatureAction::default(), &mut obs_top)
            .unwrap();
        assert!(
            obs_top.self_goal[0] < 0.0 && obs_top.self_goal[1] < 0.0,
            "{label}: standing on top of 1-2 pipe must pull goal LEFT and DOWN, got ({}, {})",
            obs_top.self_goal[0] * NES_SENSOR_RANGE_PX,
            obs_top.self_goal[1] * NES_SENSOR_RANGE_PX
        );

        // Pipe-top score must NOT beat floor-mouth score.
        let mut top_adapter = adapter.clone();
        let p_top = top_adapter.update_after_step(&m_top, 50, CreatureAction::default());
        let mut m_script = m.clone();
        let mut seq_script = seq;

        // `scripted_controls` must walk straight into 1-2's horizontal pipe without jumping over it.
        let mut entered_pipe = false;
        let mut best_underground = (0_u32, 0_u32, 0_u32);
        let mut emerged_score = None;
        let mut cleared = false;
        for f in 1..=700_u64 {
            let action = adapter.scripted_controls(&m_script);
            let btn = adapter.controls_to_buttons(action);
            step_btn(&mut m_script, &mut seq_script, btn);
            let p = adapter.update_after_step(&m_script, 100 + f, action);
            let ram = m_script.bus().ram();
            let area_id = ((ram[0x074e] & 3) << 5) | (ram[0x074f] & 0x1f);
            if area_id == 0x40 && ram[0x000e] == 0x08 {
                let s = (p.crossings, p.crossing_cleared, p.crossing_milli);
                if s > best_underground {
                    best_underground = s;
                }
            }
            if ram[0x000e] == 0x02 {
                entered_pipe = true;
            }
            if area_id == 0x25 && ram[0x000e] == 0x08 && emerged_score.is_none() {
                emerged_score = Some((p.crossings, p.crossing_cleared, p.crossing_milli));
            }
            if p.outcome == Some(ClockDuckOutcome::Exited) {
                cleared = true;
                break;
            }
        }
        assert!(
            entered_pipe,
            "{label}: scripted_controls must enter 1-2 exit pipe"
        );
        assert_eq!(
            (
                p_top.crossings,
                p_top.crossing_cleared,
                p_top.crossing_milli
            ),
            best_underground,
            "{label}: jumping onto pipe top must score identically to floor mouth"
        );
        let emerged = emerged_score.expect("must emerge into 0x25 overworld exit room");
        assert!(
            emerged > best_underground,
            "{label}: emerging in 0x25 ({emerged:?}) must strictly outscore underground ({best_underground:?})"
        );
        assert!(
            cleared,
            "{label}: scripted_controls must finish 1-2 exit room to flagpole"
        );
        // Keep m_top used cleanly.
        step_btn(&mut m_top, &mut seq_top, ControllerButtons::RIGHT);
    }

    // 2. World 4-2 (`0x41 -> 0x25`) and World 2-2 (`0x01 -> 0x25`): both spawn at x=2872
    // (behind mouth X 2978 / 3010) and must strictly gain progress upon entering 0x25.
    for (label, pattern, target_lvl, cam_x, start_x, start_y) in [
        (
            "4-2",
            NesSmbCoursePattern::SmbMidGame,
            (4_u8, 2_u8),
            2880_u16,
            2964_u16,
            128_u8,
        ),
        (
            "2-2",
            NesSmbCoursePattern::SmbWater,
            (2_u8, 2_u8),
            2896_u16,
            3004_u16,
            112_u8,
        ),
    ] {
        let mut m = make_machine();
        let mut adapter = SmbAdapter::new(pattern);
        let seed = (0..1000_u64)
            .find(|&s| pattern.start_level(s) == target_lvl)
            .unwrap();
        adapter.boot_to_gameplay(&mut m, seed, 0).unwrap();
        adapter.reset_episode_tracker(&m);
        let mut seq = m.last_applied_input().sequence_id + 1;
        scroll_to(&mut m, &mut seq, cam_x);
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = (start_x >> 8) as u8;
            ram[0x0086] = (start_x & 0xff) as u8;
            ram[0x00b5] = 1;
            ram[0x00ce] = start_y;
            ram[0x0057] = 0;
            ram[0x009f] = 0;
            ram[0x001d] = 0;
        }
        step_btn(&mut m, &mut seq, ControllerButtons::NONE);
        let mut obs = CreatureObservation::default();
        adapter
            .observe_into(&m, 10, CreatureAction::default(), &mut obs)
            .unwrap();
        assert!(
            obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5),
            "{label}: exit pipe must emit ClockExit"
        );
        let mut best_before = (0_u32, 0_u32, 0_u32);
        let mut emerged = None;
        let mut after_walk = None;
        let mut cleared = false;
        for f in 1..=700_u64 {
            let area_now = ((m.bus().ram()[0x074e] & 3) << 5) | (m.bus().ram()[0x074f] & 0x1f);
            let (action, btn) = if area_now == 0x25 {
                let a = adapter.scripted_controls(&m);
                (a, adapter.controls_to_buttons(a))
            } else {
                (CreatureAction::default(), ControllerButtons::RIGHT)
            };
            step_btn(&mut m, &mut seq, btn);
            let p = adapter.update_after_step(&m, 100 + f, action);
            let ram = m.bus().ram();
            let area_id = ((ram[0x074e] & 3) << 5) | (ram[0x074f] & 0x1f);
            let s = (p.crossings, p.crossing_cleared, p.crossing_milli);
            if area_id != 0x25 && ram[0x000e] == 0x08 && s > best_before {
                best_before = s;
            }
            if area_id == 0x25 && ram[0x000e] == 0x08 {
                if emerged.is_none() {
                    emerged = Some(s);
                } else if after_walk.is_none() && SmbAdapter::mario_world_x_u16(ram) >= 2960 {
                    after_walk = Some(s);
                }
            }
            if p.outcome == Some(ClockDuckOutcome::Exited) {
                cleared = true;
                break;
            }
        }
        let emerged = emerged.unwrap_or_else(|| panic!("{label}: did not emerge in 0x25"));
        let after_walk = after_walk.unwrap_or_else(|| panic!("{label}: did not walk in 0x25"));
        assert!(
            emerged > best_before,
            "{label}: 0x25 exit spawn ({emerged:?}) must outscore pre-pipe ({best_before:?})"
        );
        assert!(
            after_walk > emerged,
            "{label}: walking in 0x25 ({after_walk:?}) must increase over spawn ({emerged:?})"
        );
        assert!(cleared, "{label}: must clear 0x25 flagpole room");
    }

    // 3. World 1-1 bonus room (`0x25 -> 0x42 -> 0x25`): `0x1F` emits ClockExit inside bonus
    // room and returning to 1-1 does NOT falsely trigger exit-room bonus credit.
    {
        let mut m = make_machine();
        let mut adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_1);
        adapter.boot_to_gameplay(&mut m, 1, 0).unwrap();
        adapter.reset_episode_tracker(&m);
        let mut seq = m.last_applied_input().sequence_id + 1;
        scroll_to(&mut m, &mut seq, 800);
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = (920 >> 8) as u8;
            ram[0x0086] = (920 & 0xff) as u8;
            ram[0x00b5] = 1;
            ram[0x00ce] = 112;
            ram[0x0057] = 0;
            ram[0x009f] = 0;
            ram[0x001d] = 0;
        }
        let mut saw_bonus_clock_exit = false;
        let mut placed_at_exit = false;
        let mut returned_progress = None;
        for f in 1..=450_u64 {
            let area_now = ((m.bus().ram()[0x074e] & 3) << 5) | (m.bus().ram()[0x074f] & 0x1f);
            let sub_now = m.bus().ram()[0x000e];
            if area_now == 0x42 && sub_now == 0x08 && !placed_at_exit {
                let mut obs = CreatureObservation::default();
                adapter
                    .observe_into(&m, f, CreatureAction::default(), &mut obs)
                    .unwrap();
                saw_bonus_clock_exit = obs
                    .objects
                    .iter()
                    .any(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5);
                let ram = m.bus_mut().ram_mut();
                ram[0x006d] = 0;
                ram[0x0086] = 184;
                ram[0x00ce] = 176;
                ram[0x001d] = 0;
                placed_at_exit = true;
            }
            let btn = if area_now == 0x25 && f < 80 {
                ControllerButtons::DOWN
            } else {
                ControllerButtons::RIGHT
            };
            step_btn(&mut m, &mut seq, btn);
            let p = adapter.update_after_step(&m, f, CreatureAction::default());
            let area_after = ((m.bus().ram()[0x074e] & 3) << 5) | (m.bus().ram()[0x074f] & 0x1f);
            if placed_at_exit && area_after == 0x25 && m.bus().ram()[0x000e] == 0x08 {
                returned_progress = Some((p.crossings, p.crossing_cleared));
                break;
            }
        }
        assert!(
            saw_bonus_clock_exit,
            "1-1 bonus exit pipe must emit ClockExit"
        );
        assert_eq!(
            returned_progress,
            Some((5, 0)),
            "1-1 bonus return at x=2616 must score exact distance (2616-40=2576 -> 5 zones, 0 gaps)"
        );
    }
}

#[test]
fn smb_flagpoles_bonus_rooms_8_4_springs_and_rom_signature_fixes() {
    use super::polar::NES_SENSOR_RANGE_PX;
    use engine_common::{ClockDuckOutcome, NesSmbCoursePattern, brain_controls::CreatureControls};
    use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind};

    const HAZARD_ENABLED_COL: usize = 1 + ObjectKind::ClockExit as usize + 9;
    const ACTIVE_FRAME_COL: usize = HAZARD_ENABLED_COL + 1;

    let make_ram = |world: u8, level: u8, area_id: u8, x: u16| {
        let mut ram = [0_u8; 0x800];
        ram[0x000e] = 0x08;
        ram[0x00b5] = 1;
        ram[0x00ce] = 144;
        ram[0x074e] = (area_id >> 5) & 0x03;
        ram[0x074f] = area_id & 0x1f;
        ram[0x075a] = 2;
        ram[0x075f] = world;
        ram[0x075c] = level;
        ram[0x0760] = 2;
        ram[0x0770] = 1;
        ram[0x0772] = 3;
        ram[0x006d] = (x >> 8) as u8;
        ram[0x0086] = (x & 0xff) as u8;
        ram
    };
    let set_x = |ram: &mut [u8; 0x800], x: u16| {
        ram[0x006d] = (x >> 8) as u8;
        ram[0x0086] = (x & 0xff) as u8;
    };
    let set_area = |ram: &mut [u8; 0x800], area_id: u8| {
        ram[0x074e] = (area_id >> 5) & 0x03;
        ram[0x074f] = area_id & 0x1f;
    };
    let prog_val =
        |p: scenario_clock::duck_training::DuckProgress| p.crossings * 1000 + p.crossing_milli;
    let set_tile = |ram: &mut [u8; 0x800], col: usize, row: usize, tile: u8| {
        let page = (col / 16) & 1;
        let c = col % 16;
        ram[0x0500 + page * (16 * 13) + row * 16 + c] = tile;
    };

    // 1. Flagpole over-jump clamp + camera-scroll irreversibility (`cam_x > flagpole_x + 16`),
    //    preserving airborne recovery while the flagpole stays on screen (`x = 3248..3272`),
    //    plus mid-shaft goal aiming (`world_y = 104`).
    {
        let mut ram = make_ram(1, 0, 0x28, 40); // 2-1 (`flagpole_x = 3200`)
        let mut adapter = SmbAdapter::new(NesSmbCoursePattern::SmbWorld2);
        adapter.reset_from_ram(&ram);
        set_x(&mut ram, 3200);
        ram[0x071a] = (3088 >> 8) as u8;
        ram[0x071c] = (3088 & 0xff) as u8;
        let p_shaft = adapter.update_from_ram(&ram, 100);
        assert_eq!(p_shaft.outcome, None);
        // Airborne over-jump (`x = 3272`, `cam_x = 3160 <= 3216`) is still recoverable in SMB1
        // and earns 0 extra progress!
        set_x(&mut ram, 3272);
        ram[0x071a] = (3160 >> 8) as u8;
        ram[0x071c] = (3160 & 0xff) as u8;
        let p_behind = adapter.update_from_ram(&ram, 101);
        assert_eq!(
            p_behind.outcome, None,
            "recoverable airborne over-jump with flagpole still on screen must not fail early"
        );
        assert_eq!(
            prog_val(p_behind),
            prog_val(p_shaft),
            "passing behind 2-1 flagpole must earn 0 extra progress"
        );
        // Once SMB1's left-locked camera scrolls the flagpole off-screen (`cam_x = 3217 > 3216`),
        // touching the flagpole is physically impossible -> fails immediately!
        set_x(&mut ram, 3330);
        ram[0x071a] = (3217 >> 8) as u8;
        ram[0x071c] = (3217 & 0xff) as u8;
        let p_dead = adapter.update_from_ram(&ram, 102);
        assert_eq!(
            p_dead.outcome,
            Some(ClockDuckOutcome::Fell),
            "scrolling 2-1 flagpole off the left edge (`cam_x > 3216`) must fail immediately"
        );
        // Fallback without camera scroll (`x >= flagpole_x + 160`) also fails immediately.
        let mut ram_fb = make_ram(1, 0, 0x28, 40);
        let mut fb_adapter = SmbAdapter::new(NesSmbCoursePattern::SmbWorld2);
        fb_adapter.reset_from_ram(&ram_fb);
        set_x(&mut ram_fb, 3360);
        assert_eq!(
            fb_adapter.update_from_ram(&ram_fb, 50).outcome,
            Some(ClockDuckOutcome::Fell)
        );
        // Normal flagpole grab + castle walk past `3248` while `$000E = 0x05` must NOT fail!
        let mut ram_win = make_ram(0, 0, 0x25, 40); // 1-1 (`flagpole_x = 3168`)
        let mut win_adapter = SmbAdapter::new(NesSmbCoursePattern::SmbWorld1);
        win_adapter.reset_from_ram(&ram_win);
        set_x(&mut ram_win, 3168);
        ram_win[0x000e] = 0x04;
        assert_eq!(win_adapter.update_from_ram(&ram_win, 200).outcome, None);
        set_x(&mut ram_win, 3250);
        ram_win[0x000e] = 0x05; // walking into castle during cutscene
        assert_eq!(
            win_adapter.update_from_ram(&ram_win, 250).outcome,
            None,
            "normal castle walk past flagpole_x+48 during $000E=0x05 must not fail"
        );

        // Mid-shaft flagpole goal aiming: place full flagpole (`0x24` at r00, `0x25` at r01..r09).
        let mut f_ram = make_ram(0, 0, 0x25, 3072);
        f_ram[0x071a] = (3008 >> 8) as u8;
        f_ram[0x071c] = (3008 & 0xff) as u8;
        f_ram[0x0725] = 13;
        f_ram[0x00ce] = 176; // Small Mario center world_y = 240 - 200 = 40
        set_tile(&mut f_ram, 198, 0, 0x24); // orb: world_y = 200
        for r in 1..=9 {
            set_tile(&mut f_ram, 198, r, 0x25); // shaft: row 6 -> world_y = 104
        }
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&f_ram, 1, CreatureControls::default(), &mut obs)
            .unwrap();
        let goal_dy = obs.self_goal[1] * NES_SENSOR_RANGE_PX;
        assert!(
            (goal_dy - (104.0 - 40.0)).abs() < 1.0,
            "flagpole goal must aim at mid-shaft row 6 (dy=+64), not top orb (dy=+160); got dy={goal_dy}"
        );
    }

    // 2. Castle Axe (`0xC5`): solid in `solid_rows` (visible to polar rays from the side),
    //    emits `ClockExit`, and clamps overshoot into Toad/Peach room across all 6 castles.
    {
        let mut ram = make_ram(0, 3, 0x60, 40); // 1-4 (`axe_x = 2256`)
        let mut adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_4);
        adapter.reset_from_ram(&ram);
        set_x(&mut ram, 2256);
        let p_axe = adapter.update_from_ram(&ram, 100);
        set_x(&mut ram, 2400); // overshot into Toad's room
        let p_toad = adapter.update_from_ram(&ram, 110);
        assert_eq!(p_toad.outcome, None);
        assert_eq!(
            prog_val(p_toad),
            prog_val(p_axe),
            "overshooting castle axe into Toad room must earn 0 extra progress"
        );
        // Side-solidity check: place Mario at col 14 row 6 right next to `$C5` at col 13 row 6
        // with NO other solid tiles; nearest solid surface must detect `$C5` to Mario's left!
        let mut axe_ram = make_ram(0, 3, 0x60, 224); // col 14, center x=232
        axe_ram[0x071a] = 0;
        axe_ram[0x071c] = 0;
        axe_ram[0x0725] = 1;
        axe_ram[0x00ce] = 112; // Small Mario center Y = 240 - 136 = 104 (exact row 6 center)
        set_tile(&mut axe_ram, 13, 6, 0xc5); // Axe at x=208..224, y=96..112
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&axe_ram, 10, CreatureControls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.geometry.nearest[0] > 0.5 && obs.geometry.nearest[2] < 0.0,
            "solid castle axe ($C5) must appear as nearest solid to the left of Mario, got {:?}",
            &obs.geometry.nearest[..4]
        );
        assert!(
            obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5),
            "castle axe ($C5) must still emit ClockExit"
        );
    }

    // 3. Cloud Bonus Room Exit (`0x2B`/`0x34`, `$0743 == 3`) survives `y_hi >= 2`,
    //    while `0x2F` Cloud Warp Zone fails immediately on active entry!
    {
        let mut ram = make_ram(1, 0, 0x28, 1320); // 2-1
        let mut adapter = SmbAdapter::new(NesSmbCoursePattern::SmbWorld2);
        adapter.reset_from_ram(&ram);
        let p_pre = adapter.update_from_ram(&ram, 10);
        // Enter Cloud Bonus `0x2B` with `$0743 = 3`.
        set_area(&mut ram, 0x2b);
        ram[0x0743] = 3;
        set_x(&mut ram, 40);
        let _ = adapter.update_from_ram(&ram, 20);
        set_x(&mut ram, 1200);
        let p_cloud = adapter.update_from_ram(&ram, 30);
        assert_eq!(
            prog_val(p_cloud),
            prog_val(p_pre),
            "Cloud Bonus 0x2B must not feed fake progress into main-level max_progress_px"
        );
        // Drop off bottom of cloud through the exact ROM transition sequence (Codex B1):
        // frame 564: `$0772=0, $0743=3, $00B5=4`
        // frame 565: `$0772=0, $0743=0, $00B5=4` (`$0743` clears 1 frame before `$00B5` resets!)
        // frame 566: `$0772=1, $0743=0, $00B5=0` (parent area `0x28` loading)
        // frame 618: `$0772=3, $0743=0, $00B5=1` (back in parent gameplay)
        for (i, (area, task, cloud_ov, y_hi)) in [
            (0x2b_u8, 3_u8, 3_u8, 2_u8),
            (0x2b, 3, 3, 3),
            (0x2b, 0, 3, 4),
            (0x2b, 0, 0, 4),
            (0x28, 1, 0, 0),
            (0x28, 3, 0, 1),
        ]
        .into_iter()
        .enumerate()
        {
            set_area(&mut ram, area);
            ram[0x0772] = task;
            ram[0x0743] = cloud_ov;
            ram[0x00b5] = y_hi;
            assert!(
                !SmbAdapter::is_ram_dying(&ram),
                "Cloud Bonus return step {i} (area={area:#x} task={task} $0743={cloud_ov} y_hi={y_hi}) must not report is_ram_dying"
            );
            assert_eq!(
                adapter.update_from_ram(&ram, 31 + i as u64).outcome,
                None,
                "Cloud Bonus return step {i} must not terminate as Fell"
            );
        }
        // Normal pit (`$0772 = 3, $0743 = 0, y_hi = 2`) still dies immediately!
        ram[0x0772] = 3;
        ram[0x0743] = 0;
        ram[0x00b5] = 2;
        assert!(SmbAdapter::is_ram_dying(&ram));

        // 4-2 Cloud Warp Zone (`0x2F`) fails IMMEDIATELY on first active frame (`x = 40`).
        let warp_ram = make_ram(3, 1, 0x2f, 40);
        let mut warp_adapter = SmbAdapter::new(NesSmbCoursePattern::SmbMidGame);
        warp_adapter.reset_from_ram(&warp_ram);
        assert_eq!(
            warp_adapter.update_from_ram(&warp_ram, 1).outcome,
            Some(ClockDuckOutcome::Fell),
            "4-2 Cloud Warp Zone 0x2F must fail immediately upon active entry"
        );
    }

    // 4. Optional Bonus Rooms (`0x42` 6-2 `+1,952 px` exploit & underwater `0x00` bonus)
    //    never inflate `max_progress_px`, do not falsely stall, and score honestly on return!
    {
        let mut ram = make_ram(5, 1, 0x23, 40); // 6-2
        let mut adapter = SmbAdapter::new(NesSmbCoursePattern::SmbLateGame);
        adapter.reset_from_ram(&ram);
        set_x(&mut ram, 304); // Pipe #1 at pg1c3
        let p_pipe1 = adapter.update_from_ram(&ram, 50);
        // Enter 0x42 pg8 (`raw_x = 2072..2274`)!
        set_area(&mut ram, 0x42);
        set_x(&mut ram, 2072);
        let _ = adapter.update_from_ram(&ram, 60);
        for step in 0..200_u64 {
            set_x(&mut ram, 2072 + step as u16);
            let p = adapter.update_from_ram(&ram, 61 + step);
            assert_eq!(
                p.outcome, None,
                "walking across 0x42 bonus room must not stall"
            );
            assert_eq!(
                prog_val(p),
                prog_val(p_pipe1),
                "6-2 bonus room 0x42 pg8 must earn ZERO fake main-level progress"
            );
        }
        // Return to 6-2 pg2 (`x = 552`): honest progress (`552 - 40 = 512 px` = 1 crossing)!
        set_area(&mut ram, 0x23);
        set_x(&mut ram, 552);
        let p_return = adapter.update_from_ram(&ram, 300);
        assert_eq!(
            (p_return.crossings, p_return.crossing_milli),
            (1, 0),
            "returning from 6-2 0x42 pg8 to pg2 (x=552) must score honest 512 px, not +1952 px"
        );

        // 5-2 / 6-2 Water Bonus (`0x00` with `$0704 = 1`) also earns 0 fake progress inside bonus!
        ram[0x0704] = 1;
        set_area(&mut ram, 0x00);
        set_x(&mut ram, 40);
        let _ = adapter.update_from_ram(&ram, 310);
        set_x(&mut ram, 976);
        let p_wbonus = adapter.update_from_ram(&ram, 320);
        assert_eq!(
            prog_val(p_wbonus),
            prog_val(p_return),
            "underwater bonus 0x00 ($0704=1) must not feed fake progress into main level"
        );
    }

    // 5. World 8-4 (`0x65 <-> 0x02`, Codex N1): pre-water progress clamps at Pipe #3 (`3648`),
    //    so direct Pipe #3 entry IMMEDIATELY beats skipping into the `pg16` dead-end loop on
    //    water spawn AND detouring past Pipe #3 (`x=3759`) and turning back earns 0 extra px;
    //    `0x02` clamps at `1072`, returning `0x02 -> 0x65` unlocks the `4816` Axe bound,
    //    wrong pipes never reset stall, and damage (`$000E=0x0A`) after rewind never resets stall!
    {
        // Route A: Skip Pipe #3 and run into the `pg16` dead-end loop (`x=3970`).
        let mut loop_ram = make_ram(7, 3, 0x65, 40);
        let mut loop_adapter = SmbAdapter::new(NesSmbCoursePattern::SmbLateGame);
        loop_adapter.reset_from_ram(&loop_ram);
        set_x(&mut loop_ram, 3970);
        let p_dead_loop = loop_adapter.update_from_ram(&loop_ram, 100);

        // Route B: Detour past Pipe #3 to `x=3759`, turn back to `x=3656`, enter `0x02` at `x=56`.
        let mut detour_ram = make_ram(7, 3, 0x65, 40);
        let mut detour_adapter = SmbAdapter::new(NesSmbCoursePattern::SmbLateGame);
        detour_adapter.reset_from_ram(&detour_ram);
        set_x(&mut detour_ram, 3759);
        let _ = detour_adapter.update_from_ram(&detour_ram, 100);
        set_x(&mut detour_ram, 3656);
        let _ = detour_adapter.update_from_ram(&detour_ram, 105);
        detour_ram[0x000e] = 0x03;
        let _ = detour_adapter.update_from_ram(&detour_ram, 110);
        set_area(&mut detour_ram, 0x02);
        detour_ram[0x0704] = 1;
        set_x(&mut detour_ram, 56);
        let _ = detour_adapter.update_from_ram(&detour_ram, 120);
        detour_ram[0x000e] = 0x08;
        let p_detour_water = detour_adapter.update_from_ram(&detour_ram, 121);

        // Route C: Direct Pipe #3 (`x=3656`) -> `0x02` spawn at `x=56`.
        let mut ram = make_ram(7, 3, 0x65, 40);
        let mut adapter = SmbAdapter::new(NesSmbCoursePattern::SmbLateGame);
        adapter.reset_from_ram(&ram);
        set_x(&mut ram, 3656); // Pipe #3 at pg14c4
        let p_pipe3 = adapter.update_from_ram(&ram, 100);
        assert_eq!(
            prog_val(p_dead_loop),
            prog_val(p_pipe3),
            "Codex N1: running past Pipe #3 into pg16 loop must earn 0 extra px over Pipe #3"
        );
        // Enter 0x02 underwater room!
        ram[0x000e] = 0x03;
        let _ = adapter.update_from_ram(&ram, 110);
        set_area(&mut ram, 0x02);
        ram[0x0704] = 1;
        set_x(&mut ram, 56);
        let _ = adapter.update_from_ram(&ram, 120);
        ram[0x000e] = 0x08;
        let p_water_start = adapter.update_from_ram(&ram, 121);
        assert!(
            prog_val(p_water_start) > prog_val(p_dead_loop),
            "Codex N1: direct 0x02 spawn ({}) must IMMEDIATELY outrank skipping Pipe #3 ({})",
            prog_val(p_water_start),
            prog_val(p_dead_loop)
        );
        assert_eq!(
            prog_val(p_detour_water),
            prog_val(p_water_start),
            "Codex N1: detouring to x=3759 before Pipe #3 must earn 0 extra px over direct entry"
        );
        set_x(&mut ram, 1072);
        let p_water_end = adapter.update_from_ram(&ram, 200);
        assert!(prog_val(p_water_end) > prog_val(p_water_start));
        // Overshooting 0x02 `0x6C` pipe (`x=1090`) earns 0 extra px!
        set_x(&mut ram, 1090);
        assert_eq!(
            prog_val(adapter.update_from_ram(&ram, 201)),
            prog_val(p_water_end),
            "0x02 overshoot past 1072 must earn 0 extra px"
        );
        // Exit `0x02 -> 0x65 pg16` (`x=4136`) -> Bowser Axe (`x=4816`) advances monotonically!
        ram[0x000e] = 0x02;
        let _ = adapter.update_from_ram(&ram, 210);
        set_area(&mut ram, 0x65);
        ram[0x0704] = 0;
        set_x(&mut ram, 4136);
        let _ = adapter.update_from_ram(&ram, 220);
        ram[0x000e] = 0x08;
        let p_pg16 = adapter.update_from_ram(&ram, 221);
        assert!(prog_val(p_pg16) > prog_val(p_water_end));
        set_x(&mut ram, 4816);
        let p_axe = adapter.update_from_ram(&ram, 260);
        assert!(prog_val(p_axe) > prog_val(p_pg16));
        // Overshooting 8-4 axe earns 0 extra px.
        set_x(&mut ram, 4920);
        assert_eq!(
            prog_val(adapter.update_from_ram(&ram, 261)),
            prog_val(p_axe)
        );

        // 8-4 wrong trap pipe (`pg3c3` `x=816 -> pg1` `x=296` with `$000E = 0x03`) must NOT reset
        // `area_stall_anchor_x`, so looping `pg1 -> pg3c3 -> pg1` stalls out cleanly!
        let mut trap_ram = make_ram(7, 3, 0x65, 40);
        let mut trap_adapter = SmbAdapter::new(NesSmbCoursePattern::SmbLateGame);
        trap_adapter.reset_from_ram(&trap_ram);
        set_x(&mut trap_ram, 816);
        let _ = trap_adapter.update_from_ram(&trap_ram, 10);
        let mut stalled = false;
        let mut tick = 20_u64;
        for _ in 0..8 {
            trap_ram[0x000e] = 0x03; // Pipe transition
            let _ = trap_adapter.update_from_ram(&trap_ram, tick);
            tick += 1;
            set_x(&mut trap_ram, 296); // Emerge back at pg1
            trap_ram[0x000e] = 0x08;
            for step in 0..65_u64 {
                set_x(&mut trap_ram, 296 + (step * 8) as u16); // Walk back to 816
                let p = trap_adapter.update_from_ram(&trap_ram, tick);
                tick += 1;
                if p.outcome == Some(ClockDuckOutcome::TimedOut) {
                    stalled = true;
                    break;
                }
            }
            if stalled {
                break;
            }
        }
        assert!(
            stalled,
            "8-4 wrong trap pipe loop (`0x65 -> 0x65 pg1`) must stall out instead of resetting stall forever"
        );

        // Damage (`$000E = 0x0A`) after a 4-4 castle rewind must NOT reset `area_stall_anchor_x`!
        let mut dmg_ram = make_ram(3, 3, 0x61, 40);
        let mut dmg_adapter = SmbAdapter::new(NesSmbCoursePattern::SmbMidGame);
        dmg_adapter.reset_from_ram(&dmg_ram);
        set_x(&mut dmg_ram, 1400);
        let _ = dmg_adapter.update_from_ram(&dmg_ram, 10);
        set_x(&mut dmg_ram, 376); // -1024 px rewind
        let _ = dmg_adapter.update_from_ram(&dmg_ram, 11);
        dmg_ram[0x000e] = 0x0a; // Big Mario shrinking from damage
        let _ = dmg_adapter.update_from_ram(&dmg_ram, 12);
        dmg_ram[0x000e] = 0x08;
        let mut dmg_stalled = false;
        for step in 0..320_u64 {
            set_x(&mut dmg_ram, (376 + step * 2) as u16); // moving forward but still < 1400
            if dmg_adapter.update_from_ram(&dmg_ram, 13 + step).outcome
                == Some(ClockDuckOutcome::TimedOut)
            {
                dmg_stalled = true;
                break;
            }
        }
        assert!(
            dmg_stalled,
            "damage animation ($000E=0x0A) after castle rewind must not reset area_stall_anchor_x"
        );
    }

    // 6. Mandatory Jumpsprings (`0x67`/`0x68` tiles and active `enemy_id == 0x32`) stay solid
    //    AND emit `ClockEntrance { active_frame: true }` ahead of floating coins!
    {
        let mut s_ram = make_ram(1, 0, 0x28, 64);
        s_ram[0x071a] = 0;
        s_ram[0x071c] = 0;
        s_ram[0x0725] = 1;
        set_tile(&mut s_ram, 6, 9, 0x67); // spring top
        set_tile(&mut s_ram, 6, 10, 0x68); // spring bottom
        set_tile(&mut s_ram, 8, 9, 0xc2); // coin (`active_frame: false`)
        let adapter = SmbAdapter::new(NesSmbCoursePattern::SmbWorld2);
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&s_ram, 1, CreatureControls::default(), &mut obs)
            .unwrap();
        let active_springs = obs
            .objects
            .iter()
            .filter(|r| {
                r[0] > 0.5
                    && r[ObjectKind::ClockEntrance as usize] > 0.5
                    && r[ACTIVE_FRAME_COL] > 0.5
                    && r[HAZARD_ENABLED_COL] < 0.5
            })
            .count();
        assert_eq!(
            active_springs, 1,
            "2-tile jumpspring ($67/$68) must emit exactly 1 non-hazard ClockEntrance with active_frame=1"
        );
        // Codex N2: While the ROM retains `$67`/`$68` tiles during full compression, active
        // `enemy_id == 0x32` compressed 24 px down (`y=192 -> world_y=32` vs tile `world_y=56`)
        // must STILL emit exactly 1 active `ClockEntrance` (never a duplicate phantom landmark!).
        s_ram[0x000f] = 1;
        s_ram[0x0016] = 0x32;
        s_ram[0x0087] = 96;
        s_ram[0x00b6] = 1;
        for spring_y in [176_u8, 184, 192, 200] {
            s_ram[0x00cf] = spring_y;
            adapter
                .encode_ram_into(&s_ram, 2, CreatureControls::default(), &mut obs)
                .unwrap();
            let count_both = obs
                .objects
                .iter()
                .filter(|r| {
                    r[0] > 0.5
                        && r[ObjectKind::ClockEntrance as usize] > 0.5
                        && r[ACTIVE_FRAME_COL] > 0.5
                        && r[HAZARD_ENABLED_COL] < 0.5
                })
                .count();
            assert_eq!(
                count_both, 1,
                "Codex N2: $67/$68 tiles + active 0x32 sprite (y={spring_y}) must emit exactly 1 spring landmark"
            );
        }
        // Fallback when static `$67`/`$68` tiles are absent: `0x32` still emits 1 spring landmark.
        set_tile(&mut s_ram, 6, 9, 0x00);
        set_tile(&mut s_ram, 6, 10, 0x00);
        s_ram[0x00cf] = 176;
        adapter
            .encode_ram_into(&s_ram, 3, CreatureControls::default(), &mut obs)
            .unwrap();
        assert_eq!(
            obs.objects
                .iter()
                .filter(|r| {
                    r[0] > 0.5
                        && r[ObjectKind::ClockEntrance as usize] > 0.5
                        && r[ACTIVE_FRAME_COL] > 0.5
                })
                .count(),
            1,
            "active compressed jumpspring (enemy_id=0x32) must provide fallback ClockEntrance when tiles absent"
        );
    }

    // 7. Authentic SMB1 ROM discovery (Codex N3): rejects `Xevious.nes` (PRG "NINTENDO")
    //    and selects `smb.nes` (CHR "NINTENDO" + PRG "MARIO"/"WORLD") via the directory
    //    helper directly (independent of `SPACEWARS_NES_SMB_ROM` or global registration).
    {
        let dir = tempfile::tempdir().unwrap();
        // Fake `A_Xevious.nes` sorted alphabetically BEFORE `smb.nes` with "NINTENDO" in PRG-ROM.
        let mut xevious = NromBuilder::new_32k();
        xevious.write(0xa8bd, &[0x17, 0x12, 0x17, 0x1d, 0x0e, 0x17, 0x0d, 0x18]);
        let xev_path = dir.path().join("A_Xevious.nes");
        std::fs::write(&xev_path, xevious.build()).unwrap();
        let xev_img = smb::load_rom_path(&xev_path).unwrap();
        assert!(
            !smb::is_smb1_cartridge(&xev_img, Some("A_Xevious.nes")),
            "Xevious-like NROM 32K/8K with PRG NINTENDO must NOT match is_smb1_cartridge"
        );

        let mut real_smb = NromBuilder::new_32k();
        real_smb.write_chr(0x1fab, &[0x17, 0x12, 0x17, 0x1d, 0x0e, 0x17, 0x0d, 0x18]);
        real_smb.write(0x8755, &[0x16, 0x0a, 0x1b, 0x12, 0x18]);
        real_smb.write(0x875d, &[0x20, 0x18, 0x1b, 0x15, 0x0d]);
        let smb_path = dir.path().join("smb.nes");
        std::fs::write(&smb_path, real_smb.build()).unwrap();
        let smb_img = smb::load_rom_path(&smb_path).unwrap();
        assert!(
            smb::is_smb1_cartridge(&smb_img, None),
            "Codex N3: authentic synthetic SMB1 cartridge must match without a filename hint"
        );

        let discovered = smb::discover_smb_rom_in_dir_matching(dir.path(), None)
            .expect("directory discovery must locate synthetic smb.nes");
        assert_eq!(
            smb::format_rom_identity(discovered.identity()),
            smb::format_rom_identity(smb_img.identity()),
            "SMB1 auto-discovery must pick authentic smb.nes over Xevious.nes"
        );
    }
}

#[test]
#[ignore = "requires local NTSC SMB1 ROM (roms/smb.nes)"]
fn smb_real_rom_flagpoles_bonus_rooms_and_8_4() {
    use super::NesGameAdapter;
    use super::polar::NES_SENSOR_RANGE_PX;
    use engine_nes::{
        AudioOutput, ControllerButtons, FrameInput, MachineConfig, NesMachine, VideoOutput,
    };

    const ACTIVE_FRAME_COL: usize = 1 + ObjectKind::ClockExit as usize + 10;

    // 1. Verify auto-discovery on real `~/.config/spacewars/roms` selects `smb.nes`, NOT `Xevious.nes`!
    let rom = smb::resolve_rom().expect("local smb.nes required");
    assert!(
        smb::is_smb1_cartridge(&rom, None),
        "auto-discovered ROM must match authentic SMB1 PRG+CHR signatures even without filename hint"
    );

    let make_machine = || {
        NesMachine::power_on(
            (*rom).clone(),
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        )
    };
    let step_btn = |m: &mut NesMachine, seq: &mut u64, btn: ControllerButtons| {
        m.run_frame_with_input(FrameInput::new(*seq, [btn, ControllerButtons::NONE]))
            .unwrap();
        *seq += 1;
    };
    let scroll_to = |m: &mut NesMachine, seq: &mut u64, target_cam_x: u16| {
        for _ in 0..4500 {
            let cam_x = {
                let ram = m.bus().ram();
                (u16::from(ram[0x071a]) << 8) | u16::from(ram[0x071c])
            };
            if cam_x >= target_cam_x {
                break;
            }
            {
                let ram = m.bus_mut().ram_mut();
                ram[0x079e] = 20;
                ram[0x00b5] = 0;
                ram[0x00ce] = 224;
                ram[0x009f] = 0;
                ram[0x001d] = 0;
                for s in 0..5 {
                    if ram[0x0016 + s] != 0x32 {
                        ram[0x000f + s] = 0;
                    }
                }
                let next = cam_x.saturating_add(128);
                ram[0x006d] = (next >> 8) as u8;
                ram[0x0086] = (next & 0xff) as u8;
                ram[0x0057] = 0x20;
            }
            step_btn(m, seq, ControllerButtons::RIGHT);
        }
    };

    // 2. World 2-1: live mandatory jumpspring (`0x67`/`0x68`) sensing, mid-shaft flagpole goal,
    //    and immediate `Fell` when jumping past the flagpole (`x >= 3248`).
    {
        let mut m = make_machine();
        let mut adapter = SmbAdapter::new(NesSmbCoursePattern::SmbWorld2);
        let seed_2_1 = (0..1000_u64)
            .find(|&s| NesSmbCoursePattern::SmbWorld2.start_level(s) == (2, 1))
            .unwrap();
        adapter.boot_to_gameplay(&mut m, seed_2_1, 0).unwrap();
        adapter.reset_episode_tracker(&m);
        let mut seq = m.last_applied_input().sequence_id + 1;
        // Scroll to mandatory spring at pg11c12 (`x=3008`) & flagpole at pg12c8 (`x=3200`).
        scroll_to(&mut m, &mut seq, 2976);
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = (3000 >> 8) as u8;
            ram[0x0086] = (3000 & 0xff) as u8;
            ram[0x00b5] = 1;
            ram[0x00ce] = 176;
            ram[0x001d] = 0;
        }
        step_btn(&mut m, &mut seq, ControllerButtons::NONE);
        let mut obs = CreatureObservation::default();
        adapter
            .observe_into(&m, 10, CreatureAction::default(), &mut obs)
            .unwrap();
        assert!(
            obs.objects.iter().any(|r| {
                r[0] > 0.5
                    && r[ObjectKind::ClockEntrance as usize] > 0.5
                    && r[ACTIVE_FRAME_COL] > 0.5
            }),
            "2-1 real ROM must surface mandatory jumpspring as ClockEntrance with active_frame=1"
        );
        // Mid-shaft flagpole goal check (row 6 world_y=104 vs Mario world_y=40 -> dy ≈ +64, NOT +160).
        let goal_dy = obs.self_goal[1] * NES_SENSOR_RANGE_PX;
        assert!(
            goal_dy < 110.0,
            "2-1 real ROM flagpole goal must aim at mid-shaft, not top orb; got dy={goal_dy}"
        );
        // Codex N2: Land on the real 2-1 jumpspring and compress it through its full animation;
        // verify `enemy_id == 0x32` activates and active spring landmarks NEVER duplicate (> 1)!
        {
            let mut m_spring = m.clone();
            let mut seq_s = seq;
            {
                let ram = m_spring.bus_mut().ram_mut();
                ram[0x006d] = (3008 >> 8) as u8;
                ram[0x0086] = (3008 & 0xff) as u8;
                ram[0x00b5] = 1;
                ram[0x00ce] = 128; // right above spring at pg11c12r9
                ram[0x0057] = 0;
                ram[0x009f] = 1;
                ram[0x001d] = 2;
            }
            let mut saw_0x32 = false;
            for f in 1..=60_u64 {
                step_btn(&mut m_spring, &mut seq_s, ControllerButtons::NONE);
                let ram = m_spring.bus().ram();
                if (0..5).any(|s| ram[0x000f + s] != 0 && ram[0x0016 + s] == 0x32) {
                    saw_0x32 = true;
                }
                let mut sobs = CreatureObservation::default();
                adapter
                    .observe_into(&m_spring, f, CreatureAction::default(), &mut sobs)
                    .unwrap();
                let spring_count = sobs
                    .objects
                    .iter()
                    .filter(|r| {
                        r[0] > 0.5
                            && r[ObjectKind::ClockEntrance as usize] > 0.5
                            && r[ACTIVE_FRAME_COL] > 0.5
                    })
                    .count();
                assert!(
                    spring_count <= 1,
                    "Codex N2: 2-1 real ROM spring compression frame {f} must never emit >1 spring landmark (got {spring_count})"
                );
            }
            assert!(
                saw_0x32,
                "Codex N2: landing on 2-1 spring must trigger live enemy_id=0x32 animation"
            );
        }

        // Codex Q1: Recoverable airborne overshoot (`x=3248`, `cam_x=3136 <= 3216`) stays alive
        // with progress clamped at `3200`; scrolling flagpole off-screen (`cam_x > 3216`) fails!
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = (3248 >> 8) as u8;
            ram[0x0086] = (3248 & 0xff) as u8;
            ram[0x071a] = (3136 >> 8) as u8;
            ram[0x071c] = (3136 & 0xff) as u8;
            ram[0x00b5] = 1;
            ram[0x00ce] = 176;
        }
        assert_eq!(
            adapter
                .update_after_step(&m, 19, CreatureAction::default())
                .outcome,
            None,
            "Codex Q1: 2-1 recoverable overshoot with flagpole on screen must not fail early"
        );
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = (3340 >> 8) as u8;
            ram[0x0086] = (3340 & 0xff) as u8;
            ram[0x071a] = (3220 >> 8) as u8;
            ram[0x071c] = (3220 & 0xff) as u8;
        }
        assert_eq!(
            adapter
                .update_after_step(&m, 20, CreatureAction::default())
                .outcome,
            Some(ClockDuckOutcome::Fell),
            "Codex Q1: scrolling 2-1 flagpole off-screen must fail immediately"
        );
    }

    // 2b. Codex B1 real-ROM: World 2-1 (`0x28 -> 0x2B -> 0x28`) & 3-1 (`0x24 -> 0x34 -> 0x24`)
    //     Cloud Bonus drop-off exits! Verify EVERY frame through `$0772=0, $0743=0, $00B5=4`
    //     all the way to the first controllable frame back in the parent level reports
    //     `!is_ram_dying` and `outcome == None`!
    for (label, pattern, target_lvl, parent_area, cloud_area, vine_x) in [
        (
            "2-1",
            NesSmbCoursePattern::SmbWorld2,
            (2_u8, 1_u8),
            0x28_u8,
            0x2b_u8,
            1328_u16,
        ),
        (
            "3-1",
            NesSmbCoursePattern::SmbMidGame,
            (3_u8, 1_u8),
            0x24_u8,
            0x34_u8,
            2096_u16,
        ),
    ] {
        let mut m = make_machine();
        let mut adapter = SmbAdapter::new(pattern);
        let seed = (0..1000_u64)
            .find(|&s| pattern.start_level(s) == target_lvl)
            .unwrap();
        adapter.boot_to_gameplay(&mut m, seed, 0).unwrap();
        adapter.reset_episode_tracker(&m);
        let mut seq = m.last_applied_input().sequence_id + 1;
        scroll_to(&mut m, &mut seq, vine_x - 112);
        // Bump the authentic vine brick at `(vine_x, row 3 -> y=80..96)` from below!
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = ((vine_x + 4) >> 8) as u8;
            ram[0x0086] = ((vine_x + 4) & 0xff) as u8;
            ram[0x00b5] = 1;
            ram[0x00ce] = 84;
            ram[0x0057] = 0;
            ram[0x009f] = (-4_i8) as u8;
            ram[0x001d] = 1;
        }
        // Let vine sprout & grow to top of screen (~80 frames).
        for _ in 0..80 {
            step_btn(&mut m, &mut seq, ControllerButtons::NONE);
        }
        assert_eq!(
            m.bus().ram()[0x001b],
            0x2f,
            "{label} bumping vine brick at x={vine_x} must spawn vine object 0x2F in slot 5 (slot5_flag={} id={:#x})",
            m.bus().ram()[0x0014],
            m.bus().ram()[0x001b]
        );
        // Move Mario right into the grown vine shaft from `vine_x - 12` while holding UP!
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = ((vine_x - 12) >> 8) as u8;
            ram[0x0086] = ((vine_x - 12) & 0xff) as u8;
            ram[0x00b5] = 1;
            ram[0x00ce] = 48;
            ram[0x0057] = 0x10;
            ram[0x009f] = 0;
            ram[0x001d] = 1;
        }
        adapter.reset_episode_tracker(&m);
        let mut tick = 10_u64;
        let mut entered_cloud = false;
        for f in 0..650_u64 {
            let cur_area = ((m.bus().ram()[0x074e] & 3) << 5) | (m.bus().ram()[0x074f] & 0x1f);
            let btn = if cur_area == cloud_area {
                ControllerButtons::NONE
            } else if m.bus().ram()[0x001d] == 3 {
                ControllerButtons::UP
            } else {
                ControllerButtons::RIGHT | ControllerButtons::UP
            };
            step_btn(&mut m, &mut seq, btn);
            let p = adapter.update_after_step(&m, tick, CreatureAction::default());
            tick += 1;
            assert_eq!(
                p.outcome, None,
                "{label} vine climb must stay alive (f={f})"
            );
            let ram = m.bus().ram();
            let area_id = ((ram[0x074e] & 3) << 5) | (ram[0x074f] & 0x1f);
            if area_id == cloud_area && ram[0x0772] == 3 && ram[0x000e] == 0x08 {
                entered_cloud = true;
                break;
            }
        }
        assert!(
            entered_cloud,
            "{label} real ROM must climb vine into {cloud_area:#x} Cloud Bonus (area={:#x} sub={:#x} task={} float={})",
            ((m.bus().ram()[0x074e] & 3) << 5) | (m.bus().ram()[0x074f] & 0x1f),
            m.bus().ram()[0x000e],
            m.bus().ram()[0x0772],
            m.bus().ram()[0x001d]
        );
        assert_eq!(
            m.bus().ram()[0x0743],
            3,
            "{label} Cloud Bonus {cloud_area:#x} must set $0743=3"
        );
        // Drop off the bottom of the cloud and run EVERY frame through `$0772=0, $0743=0, $00B5=4`
        // all the way to the first controllable frame back in the parent level!
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x00ce] = 208;
            ram[0x009f] = 4;
            ram[0x001d] = 2;
        }
        let mut saw_cloud_clear_frame = false;
        let mut returned_to_parent = false;
        for _ in 0..240 {
            step_btn(&mut m, &mut seq, ControllerButtons::NONE);
            let ram = m.bus().ram();
            if ram[0x0743] == 0 && ram[0x00b5] >= 2 {
                saw_cloud_clear_frame = true;
            }
            assert!(
                !SmbAdapter::is_ram_dying(ram),
                "Codex B1 ({label}): Cloud Bonus exit must NEVER report is_ram_dying (task={} $0743={} y_hi={})",
                ram[0x0772],
                ram[0x0743],
                ram[0x00b5]
            );
            let p = adapter.update_after_step(&m, tick, CreatureAction::default());
            tick += 1;
            assert_eq!(
                p.outcome, None,
                "Codex B1 ({label}): Cloud Bonus exit must NEVER terminate as Fell"
            );
            let cur_area = ((ram[0x074e] & 3) << 5) | (ram[0x074f] & 0x1f);
            if cur_area == parent_area
                && ram[0x0772] == 3
                && ram[0x000e] == 0x08
                && ram[0x00b5] == 1
            {
                returned_to_parent = true;
                break;
            }
        }
        assert!(
            saw_cloud_clear_frame,
            "Codex B1 ({label}): real ROM trace must cross the $0743=0 && y_hi>=2 transition frame"
        );
        assert!(
            returned_to_parent,
            "Codex B1 ({label}): Mario must reach active controllable gameplay back in {parent_area:#x}"
        );
    }

    // 3. World 6-2 Pipe #1 (`0x23 -> 0x42 pg8 -> 0x23 pg2`): ZERO `+1,952 px` fake progress!
    {
        let mut m = make_machine();
        let mut adapter = SmbAdapter::new(NesSmbCoursePattern::SmbLateGame);
        let seed_6_2 = (0..1000_u64)
            .find(|&s| NesSmbCoursePattern::SmbLateGame.start_level(s) == (6, 2))
            .unwrap();
        adapter.boot_to_gameplay(&mut m, seed_6_2, 0).unwrap();
        adapter.reset_episode_tracker(&m);
        let mut seq = m.last_applied_input().sequence_id + 1;
        // Place Mario right on top of 6-2 Pipe #1 (`pg1c3`, x=308, y=112) and press DOWN.
        scroll_to(&mut m, &mut seq, 200);
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = (312 >> 8) as u8;
            ram[0x0086] = (312 & 0xff) as u8;
            ram[0x00b5] = 1;
            ram[0x00ce] = 112;
            ram[0x0057] = 0;
            ram[0x009f] = 0;
            ram[0x001d] = 0;
        }
        let pre_pipe = adapter.update_after_step(&m, 10, CreatureAction::default());
        let mut saw_42 = false;
        for f in 1..=260_u64 {
            let area_id = ((m.bus().ram()[0x074e] & 3) << 5) | (m.bus().ram()[0x074f] & 0x1f);
            let btn = if area_id == 0x23 && f < 60 {
                ControllerButtons::DOWN
            } else {
                ControllerButtons::RIGHT
            };
            step_btn(&mut m, &mut seq, btn);
            let p = adapter.update_after_step(&m, 10 + f, CreatureAction::default());
            let after_id = ((m.bus().ram()[0x074e] & 3) << 5) | (m.bus().ram()[0x074f] & 0x1f);
            if after_id == 0x42 && m.bus().ram()[0x000e] == 0x08 {
                saw_42 = true;
                assert_eq!(
                    (p.crossings, p.crossing_milli),
                    (pre_pipe.crossings, pre_pipe.crossing_milli),
                    "6-2 real ROM inside 0x42 pg8 must earn ZERO fake main-level progress"
                );
            }
        }
        assert!(
            saw_42,
            "6-2 real ROM must enter 0x42 pg8 bonus room via Pipe #1"
        );
    }

    // 4. World 1-4 Castle Axe (`0x60`): live `$C5` emits solid collision + `ClockExit` and
    //    overshooting into Toad's room earns 0 extra progress!
    {
        let mut m = make_machine();
        let mut adapter = SmbAdapter::new(NesSmbCoursePattern::Smb1_4);
        adapter.boot_to_gameplay(&mut m, 1, 0).unwrap();
        adapter.reset_episode_tracker(&m);
        let mut seq = m.last_applied_input().sequence_id + 1;
        scroll_to(&mut m, &mut seq, 2144);
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = (2240 >> 8) as u8;
            ram[0x0086] = (2240 & 0xff) as u8;
            ram[0x00b5] = 1;
            ram[0x00ce] = 112;
            ram[0x001d] = 0;
        }
        step_btn(&mut m, &mut seq, ControllerButtons::NONE);
        let mut obs = CreatureObservation::default();
        adapter
            .observe_into(&m, 10, CreatureAction::default(), &mut obs)
            .unwrap();
        assert!(
            obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5),
            "1-4 real ROM castle axe ($C5) must emit ClockExit"
        );
        let p_before = adapter.update_after_step(&m, 19, CreatureAction::default());
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = (2256 >> 8) as u8;
            ram[0x0086] = (2256 & 0xff) as u8;
        }
        let p_axe = adapter.update_after_step(&m, 20, CreatureAction::default());
        assert!(
            (p_axe.crossings, p_axe.crossing_milli) > (p_before.crossings, p_before.crossing_milli),
            "1-4 real ROM advancing from x=2240 to axe x=2256 must earn the final 16 px"
        );
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = (2360 >> 8) as u8;
            ram[0x0086] = (2360 & 0xff) as u8;
        }
        let p_toad = adapter.update_after_step(&m, 21, CreatureAction::default());
        assert_eq!(
            (p_toad.crossings, p_toad.crossing_milli),
            (p_axe.crossings, p_axe.crossing_milli),
            "1-4 real ROM Toad-room overshoot past axe (2256) must earn 0 extra progress"
        );
    }

    // 5. World 8-4 (`0x65`): entering wrong pipe `pg3c3` (`x=816 -> pg1`) stays in `0x65`
    //    without resetting stall anchor!
    {
        let mut m = make_machine();
        let mut adapter = SmbAdapter::new(NesSmbCoursePattern::SmbLateGame);
        let seed_8_4 = (0..1000_u64)
            .find(|&s| NesSmbCoursePattern::SmbLateGame.start_level(s) == (8, 4))
            .unwrap();
        adapter.boot_to_gameplay(&mut m, seed_8_4, 0).unwrap();
        adapter.reset_episode_tracker(&m);
        let mut seq = m.last_applied_input().sequence_id + 1;
        scroll_to(&mut m, &mut seq, 704);
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x006d] = (824 >> 8) as u8;
            ram[0x0086] = (824 & 0xff) as u8;
            ram[0x00b5] = 1;
            ram[0x00ce] = 112;
            ram[0x0057] = 0;
            ram[0x009f] = 0;
            ram[0x001d] = 0;
        }
        let _ = adapter.update_after_step(&m, 10, CreatureAction::default());
        let mut emerged_pg1 = false;
        let mut tick = 11_u64;
        for f in 0..200_u64 {
            let btn = if f < 40 {
                ControllerButtons::DOWN
            } else {
                ControllerButtons::NONE
            };
            step_btn(&mut m, &mut seq, btn);
            let _ = adapter.update_after_step(&m, tick, CreatureAction::default());
            tick += 1;
            let ram = m.bus().ram();
            if ram[0x000e] == 0x08 && SmbAdapter::mario_world_x_u16(ram) < 400 {
                emerged_pg1 = true;
                break;
            }
        }
        assert!(
            emerged_pg1,
            "8-4 real ROM pg3c3 wrong pipe must emerge at pg1"
        );
        // Verify walking forward from pg1 (x≈296) back toward x=700 (< 824) does NOT reset stall!
        let mut stalled = false;
        let mut walked_right = false;
        let emerge_x = SmbAdapter::mario_world_x_u16(m.bus().ram());
        for _ in 0..340 {
            let cur_x = SmbAdapter::mario_world_x_u16(m.bus().ram());
            let btn = if cur_x < 680 {
                ControllerButtons::RIGHT
            } else {
                ControllerButtons::NONE
            };
            step_btn(&mut m, &mut seq, btn);
            if SmbAdapter::mario_world_x_u16(m.bus().ram()) > emerge_x + 48 {
                walked_right = true;
            }
            let p = adapter.update_after_step(&m, tick, CreatureAction::default());
            tick += 1;
            if p.outcome == Some(ClockDuckOutcome::TimedOut) {
                stalled = true;
                break;
            }
        }
        assert!(
            walked_right,
            "8-4 real ROM test must actually move right after emerging at pg1"
        );
        assert!(
            stalled,
            "8-4 real ROM wrong-pipe return to pg1 must stall out without resetting stall anchor"
        );
    }
}

#[test]
fn smb2_endings_key_rooms_bosses_and_sensing_fixes() {
    use engine_common::{ClockDuckOutcome, NesSmb2CoursePattern, brain_controls::Smb2Controls};
    use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind};

    const HAZARD_ENABLED_COL: usize = 1 + ObjectKind::ClockExit as usize + 9;
    const ACTIVE_FRAME_COL: usize = HAZARD_ENABLED_COL + 1;

    let make_ram = |level: u8, area: u8, is_horiz: bool, pages: u8, wx: u16, wy: u16| {
        let mut ram = [0_u8; 2048];
        ram[0x06f3] = 1; // GameMilestoneCounter
        ram[0x0100] = 0xc0; // Gameplay
        ram[0x04ae] = 1; // AreaInitialized
        ram[0x04ed] = 2; // ExtraLives
        ram[0x0531] = level;
        ram[0x0532] = area;
        ram[0x00ec] = u8::from(is_horiz);
        ram[0x053f] = pages.saturating_sub(1);
        ram[0x0014] = (wx >> 8) as u8;
        ram[0x0028] = wx as u8;
        ram[0x001e] = (wy >> 8) as u8;
        ram[0x0032] = wy as u8;
        ram[0x0428] = (wx % 256) as u8;
        ram[0x042b] = (wy % 240) as u8;
        ram[0x04c2] = 0x1f;
        ram[0x054c] = 0xb4_u8;
        ram[0x0557] = 0x18;
        ram
    };
    let set_pos = |ram: &mut [u8], wx: u16, wy: u16| {
        ram[0x0014] = (wx >> 8) as u8;
        ram[0x0028] = wx as u8;
        ram[0x001e] = (wy >> 8) as u8;
        ram[0x0032] = wy as u8;
        ram[0x0428] = (wx % 256) as u8;
        ram[0x042b] = (wy % 240) as u8;
    };
    let prog_val =
        |p: scenario_clock::duck_training::DuckProgress| p.crossings * 1000 + p.crossing_milli;

    // 1. C1: Dynamic post-boss `$56` exit door re-scan + overshoot clamp (1-3..7-2 World Bosses).
    {
        let mut ram = make_ram(2, 4, true, 2, 64, 184); // 1-3 A4 Mouser room (2 pages, no doors yet)
        let mut prg_ram = [0_u8; 8192];
        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_3);
        adapter.reset_from_ram(&ram, &prg_ram);
        // Move to x=240, beat Mouser (`$04B8 = 1`), and write `$56` at page 1 col 8 rows 11..12 (x=392, y=200).
        set_pos(&mut ram, 240, 184);
        let _ = adapter.update_from_ram(&ram, &prg_ram, 10);
        ram[0x04b8] = 1; // BossBeaten
        prg_ram[0xf0 + 11 * 16 + 8] = 0x56;
        prg_ram[0xf0 + 12 * 16 + 8] = 0x56;
        let _ = adapter.update_from_ram(&ram, &prg_ram, 20);
        // Walk from x=240 to the `$56` door (x=392, y=200): must earn progress!
        set_pos(&mut ram, 392, 200);
        let p_at_door = adapter.update_from_ram(&ram, &prg_ram, 30);
        // Walk past `$56` into right wall (x=464): must earn 0 extra progress and point LEFT!
        set_pos(&mut ram, 464, 200);
        let p_past_door = adapter.update_from_ram(&ram, &prg_ram, 40);
        assert_eq!(
            prog_val(p_past_door),
            prog_val(p_at_door),
            "C1: walking past dynamic $56 door to x=464 must earn 0 extra progress"
        );
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&ram, &prg_ram, 40, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[0] < 0.0,
            "C1: goal from x=464 past $56 door must point LEFT back to door, got {:?}",
            &obs.self_goal[..2]
        );
    }

    // 2. C2: 7-1 A1 left-going Albatoss ride, 2-2/5-2 horizontal end-page vine exit,
    //    3-2 A0 surface vs underground, and Hawkmouth roof-overshoot clamp!
    {
        // 2a. 7-1 A1 (level 18, area 1): enter p2 (x=640), dead-end hut at p6 (x=1672).
        let mut ram = make_ram(18, 1, true, 7, 640, 128);
        let mut prg_ram = [0_u8; 8192];
        prg_ram[6 * 0xf0 + 7 * 16 + 8] = 0x51; // dead-end hut p6(8,7)
        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2LateGame);
        adapter.reset_from_ram(&ram, &prg_ram);
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&ram, &prg_ram, 1, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[0] < 0.0,
            "C2: 7-1 A1 goal must point LEFT toward p0 Rocket, not right toward p6 hut"
        );
        set_pos(&mut ram, 1200, 128);
        let p_wrong_right = adapter.update_from_ram(&ram, &prg_ram, 10);
        assert_eq!(
            prog_val(p_wrong_right),
            0,
            "C2: going right in 7-1 A1 must earn 0"
        );
        set_pos(&mut ram, 128, 128);
        let p_left = adapter.update_from_ram(&ram, &prg_ram, 20);
        assert!(
            prog_val(p_left) > 0,
            "C2: going left in 7-1 A1 toward p0 Rocket must earn progress"
        );

        // 2b. 5-2 A1 horizontal end-page vine (p9) must beat earlier optional pointer jar (p3).
        let ram = make_ram(13, 1, true, 10, 64, 160);
        let mut prg_ram = [0_u8; 8192];
        prg_ram[3 * 0xf0 + 5 * 16 + 7] = 0x6f; // optional pointer jar at p3 (x=888)
        prg_ram[9 * 0xf0 + 3 * 16 + 13] = 0x80; // end-page climbable vine at p9 (x=2520)
        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2LateGame);
        adapter.reset_from_ram(&ram, &prg_ram);
        let mut ram_past_jar = ram;
        set_pos(&mut ram_past_jar, 1500, 160);
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(
                &ram_past_jar,
                &prg_ram,
                10,
                Smb2Controls::default(),
                &mut obs,
            )
            .unwrap();
        assert!(
            obs.self_goal[0] > 0.0,
            "C2: 5-2 A1 past p3 optional jar must keep pointing RIGHT to p9 vine"
        );

        // 2c. 1-1 A5 Hawkmouth horizontal clamp with non-zero remaining distance:
        // walking from x=64 -> x=712 (32 px before Hawkmouth at x=744), then jumping onto
        // Hawkmouth's roof (x=776 -> x=820), awards only the remaining 32 px to x=744 and 0 past it.
        let mut ram = make_ram(0, 5, true, 5, 64, 144);
        let mut prg_ram = [0_u8; 8192];
        prg_ram[4 * 0xf0 + 8 * 16 + 11] = 0x51; // walled-off p4 cave door (x=1208)
        ram[0x0051] = 1;
        ram[0x0090] = 0x43; // HawkmouthLeft at x=736 -> center 744
        ram[0x0015] = (736 >> 8) as u8;
        ram[0x0029] = (736 & 0xff) as u8;
        ram[0x0033] = 112;
        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_1);
        adapter.reset_from_ram(&ram, &prg_ram);
        set_pos(&mut ram, 712, 144);
        let p_before = adapter.update_from_ram(&ram, &prg_ram, 10);
        set_pos(&mut ram, 744, 144);
        let p_mouth = adapter.update_from_ram(&ram, &prg_ram, 15);
        assert!(
            prog_val(p_mouth) > prog_val(p_before),
            "C2: advancing x=712 -> x=744 toward Hawkmouth must earn the remaining 32 px"
        );
        set_pos(&mut ram, 776, 144);
        let p_roof = adapter.update_from_ram(&ram, &prg_ram, 20);
        set_pos(&mut ram, 820, 144);
        let p_past_roof = adapter.update_from_ram(&ram, &prg_ram, 25);
        assert_eq!(
            prog_val(p_roof),
            prog_val(p_mouth),
            "C2: jumping onto Hawkmouth roof in 1-1 A5 must earn 0 extra px"
        );
        assert_eq!(
            prog_val(p_past_roof),
            prog_val(p_mouth),
            "C2: walking past Hawkmouth roof in 1-1 A5 must earn 0 extra px"
        );

        // 2d. Codex #5: 3-2 A2 leftward Hawkmouth spawn must clamp by approach direction (`entry_x > hx`)
        // so spawning Hawkmouth at x=504 while player moves 665 -> 662 earns only 3 px (not +161 px!).
        let mut ram = make_ram(7, 2, true, 4, 824, 144);
        let prg_ram = [0_u8; 8192];
        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2World3);
        adapter.reset_from_ram(&ram, &prg_ram);
        set_pos(&mut ram, 665, 144);
        let p_f76 = adapter.update_from_ram(&ram, &prg_ram, 76);
        // HawkmouthLeft spawns at x=496 -> hx=504 on frame 77 as player moves left 3 px to 662.
        ram[0x0051] = 1;
        ram[0x0090] = 0x43;
        ram[0x0015] = (496 >> 8) as u8;
        ram[0x0029] = (496 & 0xff) as u8;
        ram[0x0033] = 112;
        set_pos(&mut ram, 662, 144);
        let p_f77 = adapter.update_from_ram(&ram, &prg_ram, 77);
        let delta_milli = prog_val(p_f77) - prog_val(p_f76);
        assert!(
            delta_milli > 0 && delta_milli < 50,
            "Codex #5: spawning Hawkmouth in leftward 3-2 A2 at x=662 must earn ~3 px, not jump +161 px (delta={delta_milli})"
        );
        set_pos(&mut ram, 521, 144);
        let p_f140 = adapter.update_from_ram(&ram, &prg_ram, 140);
        assert!(
            prog_val(p_f140) > prog_val(p_f77),
            "Codex #5: continuing left 662 -> 521 in 3-2 A2 must keep earning progress"
        );
        set_pos(&mut ram, 504, 144);
        let p_at_mouth = adapter.update_from_ram(&ram, &prg_ram, 150);
        set_pos(&mut ram, 460, 144);
        let p_past_left = adapter.update_from_ram(&ram, &prg_ram, 160);
        assert_eq!(
            prog_val(p_past_left),
            prog_val(p_at_mouth),
            "Codex #5: passing leftward past Hawkmouth in 3-2 A2 must earn 0 extra px"
        );

        // 2e. Codex #4: 3-2 A1 underground enters at p7 vine (x=2000, y=16), must point LEFT to p1 vine (392, 16).
        let mut ram = make_ram(7, 1, true, 8, 2000, 16);
        let mut prg_ram = [0_u8; 8192];
        prg_ram[7 * 0xf0 + 13] = 0x80; // p7 entry vine (x=2008, y=8)
        prg_ram[0xf0 + 16 + 8] = 0x80; // p1 exit vine (x=392, y=24)
        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2World3);
        adapter.reset_from_ram(&ram, &prg_ram);
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&ram, &prg_ram, 1, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[0] < 0.0,
            "Codex #4: 3-2 A1 underground must point LEFT toward p1 vine, not back to p7 entry vine; got {:?}",
            &obs.self_goal[..2]
        );
        set_pos(&mut ram, 1833, 16);
        let p_left_a1 = adapter.update_from_ram(&ram, &prg_ram, 20);
        assert!(
            prog_val(p_left_a1) > 0,
            "Codex #4: walking left in 3-2 A1 (2000 -> 1833) must earn progress"
        );
    }

    // 3. C3 + Codex #6 + #7: 7-2 HawkmouthBoss (`0x2D`) 4-stage split (attacking -> killing hit
    //    `$0480=2,$046E=3` -> opening `$0480=10,$046E=6` -> enterable `$0480=0x30,$046E=6` ->
    //    re-closing), normal Hawkmouth `$04B5=0x30`, M2 Y+32, AND live vs episode parity!
    {
        let mut ram = make_ram(19, 4, true, 10, 2360, 144);
        let prg_ram = [0_u8; 8192];
        ram[0x04be] = (2304 >> 8) as u8; // cam_x = 2304
        ram[0x0051] = 1;
        ram[0x0090] = 0x2d; // HawkmouthBoss
        ram[0x0015] = (2480 >> 8) as u8;
        ram[0x0029] = (2480 & 0xff) as u8;
        ram[0x0033] = 112; // top-left Y=112 -> mouth Y=144!
        ram[0x0465] = 3; // 3 HP
        ram[0x046e] = 0x03; // attacking
        ram[0x0480] = 1; // attacking state
        ram[0x04b5] = 0x40; // SMB2 sets $04B5=$40 on wake-up!

        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2LateGame);
        let mut live_adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2LateGame);
        adapter.reset_from_ram(&ram, &prg_ram);
        live_adapter.reset_from_ram(&ram, &prg_ram);

        let assert_live_parity = |ep: &mut Smb2Adapter,
                                  live: &mut Smb2Adapter,
                                  ram: &[u8],
                                  prg: &[u8],
                                  tick: u64,
                                  label: &str|
         -> CreatureObservation {
            live.sync_live_area_from_ram(ram, prg);
            let mut obs_ep = CreatureObservation::default();
            let mut obs_live = CreatureObservation::default();
            ep.encode_ram_into(ram, prg, tick, Smb2Controls::default(), &mut obs_ep)
                .unwrap();
            live.encode_ram_into(ram, prg, tick, Smb2Controls::default(), &mut obs_live)
                .unwrap();
            assert_eq!(
                obs_live.smb2_extras, obs_ep.smb2_extras,
                "Codex #6 ({label}): live smb2_extras must match episode exactly"
            );
            assert_eq!(
                obs_live.self_goal, obs_ep.self_goal,
                "Codex #6 ({label}): live self_goal must match episode exactly"
            );
            assert_eq!(
                obs_live.objects, obs_ep.objects,
                "Codex #6 ({label}): live objects must match episode exactly"
            );
            obs_ep
        };

        let p0 = adapter.update_from_ram(&ram, &prg_ram, 10);
        let obs_fight = assert_live_parity(
            &mut adapter,
            &mut live_adapter,
            &ram,
            &prg_ram,
            10,
            "0x2D attacking",
        );
        assert_eq!(
            obs_fight.smb2_extras[9], 1.0,
            "C3: attacking 0x2D must set boss_active=1"
        );
        assert_eq!(
            obs_fight.smb2_extras[10], 0.0,
            "C3: attacking 0x2D must set boss_beaten=0"
        );
        assert_eq!(
            obs_fight.smb2_extras[11], 0.0,
            "C3: attacking 0x2D must NOT report hawkmouth_open=1 despite $04B5=$40"
        );

        // 2 hits (3 -> 1) advance progress, then 3rd killing hit resets EnemyHP=3 and sets
        // `$0480=2` while `$046E` is STILL `3` (unsafe for 1 frame!).
        ram[0x0465] = 1;
        let p_mid = adapter.update_from_ram(&ram, &prg_ram, 20);
        live_adapter.sync_live_area_from_ram(&ram, &prg_ram);
        assert!(prog_val(p_mid) > prog_val(p0));

        ram[0x0465] = 3; // ROM resets HP to 3 same frame!
        ram[0x0480] = 2; // Defeated, starting to open!
        ram[0x046e] = 0x03; // Still unsafe on killing frame!
        let p_defeated = adapter.update_from_ram(&ram, &prg_ram, 25);
        assert!(
            prog_val(p_defeated) > prog_val(p_mid),
            "C3: killing 3rd hit on 0x2D ($0480=2) must award full HP + boss beaten bonus"
        );
        let obs_kill_frame = assert_live_parity(
            &mut adapter,
            &mut live_adapter,
            &ram,
            &prg_ram,
            25,
            "0x2D kill frame",
        );
        assert_eq!(obs_kill_frame.smb2_extras[9], 0.0);
        assert_eq!(obs_kill_frame.smb2_extras[10], 1.0);
        assert_eq!(
            obs_kill_frame.smb2_extras[11], 0.0,
            "Codex #7: $0480=2 must NOT report hawkmouth_open=1 before $0480==$30"
        );
        assert!(
            obs_kill_frame.objects.iter().any(|r| {
                r[0] > 0.5
                    && r[ObjectKind::ClockExit as usize] > 0.5
                    && r[HAZARD_ENABLED_COL] > 0.5
                    && r[ACTIVE_FRAME_COL] < 0.5
            }),
            "Codex #7: killing frame ($046E=3, $0480=2) must stay hazard_enabled=1 and active_frame=0"
        );

        // Next frame: `$046E=6` (safe), `$0480=10` (still opening, not swallowable yet).
        ram[0x046e] = 0x06;
        ram[0x0480] = 10;
        let _ = adapter.update_from_ram(&ram, &prg_ram, 30);
        let obs_opening = assert_live_parity(
            &mut adapter,
            &mut live_adapter,
            &ram,
            &prg_ram,
            30,
            "0x2D opening",
        );
        assert_eq!(obs_opening.smb2_extras[10], 1.0);
        assert_eq!(
            obs_opening.smb2_extras[11], 0.0,
            "Codex #7: opening 0x2D ($0480=10) must keep hawkmouth_open=0"
        );
        assert!(
            obs_opening.objects.iter().any(|r| {
                r[0] > 0.5
                    && r[ObjectKind::ClockExit as usize] > 0.5
                    && r[HAZARD_ENABLED_COL] < 0.5
                    && r[ACTIVE_FRAME_COL] < 0.5
            }),
            "Codex #7: opening 0x2D ($046E=6, $0480=10) must be safe (hazard=0) and non-active (active_frame=0)"
        );

        // 46 frames later: `$0480 == $30`, `$046E == 6` -> Bank 3 `$B067` swallow doorway active!
        ram[0x0480] = 0x30;
        let _ = adapter.update_from_ram(&ram, &prg_ram, 76);
        let obs_open = assert_live_parity(
            &mut adapter,
            &mut live_adapter,
            &ram,
            &prg_ram,
            76,
            "0x2D enterable",
        );
        assert_eq!(obs_open.smb2_extras[9], 0.0);
        assert_eq!(obs_open.smb2_extras[10], 1.0);
        assert_eq!(
            obs_open.smb2_extras[11], 1.0,
            "Codex #7: fully open 0x2D ($0480=$30, $046E=6) must set hawkmouth_open=1"
        );
        let open_exit = obs_open.objects.iter().find(|r| {
            r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5 && r[ACTIVE_FRAME_COL] > 0.5
        });
        assert!(
            open_exit.is_some_and(|r| r[HAZARD_ENABLED_COL] < 0.5),
            "C3: open 0x2D doorway must be a SAFE active ClockExit"
        );
        // M2: Verify mouth Y is at oy+32 = 144 (near player center 163), NOT forehead oy+8 = 120!
        assert!(
            obs_open.self_goal[1] * 288.0 < 30.0,
            "M2: Hawkmouth goal Y should target mouth (+19 px), not forehead (+43 px); got {}",
            obs_open.self_goal[1] * 288.0
        );

        // Closing again (`$0480 = 0x10`) drops `hawkmouth_open` back to 0!
        ram[0x0480] = 0x10;
        let _ = adapter.update_from_ram(&ram, &prg_ram, 90);
        let obs_closing = assert_live_parity(
            &mut adapter,
            &mut live_adapter,
            &ram,
            &prg_ram,
            90,
            "0x2D closing",
        );
        assert_eq!(
            obs_closing.smb2_extras[11], 0.0,
            "Codex #7: closing 0x2D ($0480=0x10) must clear hawkmouth_open back to 0"
        );
    }

    // 4. C4 + Codex #3 + #11: 7-2 A4 (`p1 -> p3`, `p3 -> p2` with Key, independent `$0533: 3 -> 7`
    //    teleport without changing `KeyUsed`), plus 7-2 A2@p7 Birdo/Key -> reachable return door!
    {
        // 4a. 7-2 A4@p1 before Key: even with a p0 door present, must point RIGHT to p3(7,11) (x=888).
        let mut ram = make_ram(19, 4, true, 10, 320, 184);
        ram[0x0533] = 1;
        let mut prg_ram = [0_u8; 8192];
        prg_ram[11 * 16 + 4] = 0x51; // p0 backtrack door
        prg_ram[2 * 0xf0 + 11 * 16 + 8] = 0x50; // p2 Locked Door (x=648)
        prg_ram[3 * 0xf0 + 11 * 16 + 7] = 0x51; // p3 Key-room door (x=888)
        prg_ram[7 * 0xf0 + 11 * 16 + 7] = 0x51; // p7 exit arrival door (x=1912)
        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2LateGame);
        adapter.reset_from_ram(&ram, &prg_ram);
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&ram, &prg_ram, 1, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[0] > 0.0,
            "Codex #3: 7-2 A4@p1 before Key must point RIGHT to p3 Key-room door, not left to p0; got {:?}",
            &obs.self_goal[..2]
        );

        // 4b. 7-2 A2@p7 disconnected Key room: carrying Key must point LEFT to reachable p7 return door (x=1928),
        // NOT right past solid wall to p9 (x=2504)!
        let mut a2_ram = make_ram(19, 2, true, 10, 1970, 136);
        a2_ram[0x0533] = 7;
        a2_ram[0x009c] = 1; // Holding Key
        a2_ram[0x042d] = 0;
        a2_ram[0x0051] = 1;
        a2_ram[0x0090] = 0x3d;
        let mut a2_prg = [0_u8; 8192];
        a2_prg[7 * 0xf0 + 8 * 16 + 8] = 0x51; // p7 reachable return door (x=1928)
        a2_prg[9 * 0xf0 + 8 * 16 + 12] = 0x51; // p9 door behind solid wall (x=2504)
        let mut a2_adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2LateGame);
        a2_adapter.reset_from_ram(&a2_ram, &a2_prg);
        let p_key_grab = a2_adapter.update_from_ram(&a2_ram, &a2_prg, 10);
        set_pos(&mut a2_ram, 2020, 136);
        let p_wrong_wall = a2_adapter.update_from_ram(&a2_ram, &a2_prg, 20);
        assert_eq!(
            prog_val(p_wrong_wall),
            prog_val(p_key_grab),
            "Codex #3: moving right toward wall (1970 -> 2020) in 7-2 A2@p7 with Key must earn 0"
        );
        set_pos(&mut a2_ram, 1928, 136);
        let p_return_door = a2_adapter.update_from_ram(&a2_ram, &a2_prg, 30);
        assert!(
            prog_val(p_return_door) > prog_val(p_key_grab),
            "Codex #3: returning left to p7 door (1970 -> 1928) in 7-2 A2@p7 with Key must earn progress"
        );

        // 4c. Independent `$0533` same-area teleport detection (Codex #11):
        // KeyUsed is ALREADY 1 BEFORE `$0533` changes `3 -> 7`, so `key_phase` does NOT change!
        let mut tp_ram = make_ram(19, 4, true, 10, 648, 184);
        tp_ram[0x0533] = 3;
        tp_ram[0x04b0] = 1; // KeyUsed already 1 before teleport!
        let mut tp_adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2LateGame);
        tp_adapter.reset_from_ram(&tp_ram, &prg_ram);
        let _ = tp_adapter.update_from_ram(&tp_ram, &prg_ram, 10);
        // Now ONLY `$0533` changes `3 -> 7` (same area 4, same key_phase 2).
        tp_ram[0x0533] = 7;
        set_pos(&mut tp_ram, 1912, 184);
        let p_tp = tp_adapter.update_from_ram(&tp_ram, &prg_ram, 20);
        set_pos(&mut tp_ram, 2360, 144);
        let p_boss_hall = tp_adapter.update_from_ram(&tp_ram, &prg_ram, 30);
        assert!(
            prog_val(p_boss_hall) > prog_val(p_tp),
            "C4/Codex #11: independent $0533 3->7 teleport without key_phase change must score p7 -> p9"
        );
        tp_adapter
            .encode_ram_into(&tp_ram, &prg_ram, 30, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[0] > 0.0,
            "C4: goal after 7-2 A4@p7 teleport must point RIGHT toward p9, not left to p2/p7"
        );
    }

    // 5. C5 + C6 + C7 + Codex #1 + #2: Pointer-jar Key rooms (1-2 A3, 6-1 A1/A3), single-door Key room
    //    (1-3 A1), 1-2 A0 Key-first & post-unlock non-backtracking (`A1@p3 -> p0`), and Subspace return!
    {
        // 5a. Pointer-jar Key room (1-2 A3: $04EE=2): points DOWN before Key, UP after Key!
        let mut ram = make_ram(1, 3, false, 1, 128, 32);
        ram[0x04ee] = 2; // InJarType = PointerJar
        let prg_ram = [0_u8; 8192];
        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_2);
        adapter.reset_from_ram(&ram, &prg_ram);
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&ram, &prg_ram, 5, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[1] < -0.1,
            "Codex #2: 1-2 A3 pointer-jar Key room must point DOWN before Key pickup, got {:?}",
            &obs.self_goal[..2]
        );
        set_pos(&mut ram, 128, 160);
        let p_descend = adapter.update_from_ram(&ram, &prg_ram, 10);
        assert!(
            prog_val(p_descend) > 0,
            "Codex #2: descending in 1-2 A3 before Key pickup must earn bounded progress"
        );
        ram[0x009c] = 1; // Holding Key
        ram[0x042d] = 0;
        ram[0x0051] = 1;
        ram[0x0090] = 0x3d; // Key
        let p_grab = adapter.update_from_ram(&ram, &prg_ram, 15);
        adapter
            .encode_ram_into(&ram, &prg_ram, 15, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[1] > 0.1,
            "C5: pointer-jar Key room ($04EE=2) must point UP out of jar after grabbing Key, got {:?}",
            &obs.self_goal[..2]
        );
        set_pos(&mut ram, 128, 32);
        let p_climb = adapter.update_from_ram(&ram, &prg_ram, 20);
        assert!(
            prog_val(p_climb) > prog_val(p_grab),
            "Codex #2: climbing out of 1-2 A3 with Key must earn bounded return progress"
        );

        // 5a2. Codex #2: 6-1 A1 selects p2 real Key Jar (x=568), NOT p1 empty jar (x=328),
        //      and 6-1 A3 distinguishes descent to (104, 392) from return climb to (entry, 16)!
        let mut r61 = make_ram(15, 1, true, 4, 64, 184);
        let mut p61 = [0_u8; 8192];
        p61[0xf0 + 11 * 16 + 4] = 0x6f; // p1 empty jar (x=328 -> A5)
        p61[2 * 0xf0 + 11 * 16 + 3] = 0x6f; // p2 real Key Jar (x=568 -> A3)
        p61[3 * 0xf0 + 11 * 16 + 8] = 0x50; // p3 Locked Door
        let mut a61 = Smb2Adapter::new(NesSmb2CoursePattern::Smb2LateGame);
        a61.reset_from_ram(&r61, &p61);
        set_pos(&mut r61, 328, 184);
        let p_wrong_jar = a61.update_from_ram(&r61, &p61, 10);
        set_pos(&mut r61, 560, 184);
        let p_real_jar = a61.update_from_ram(&r61, &p61, 20);
        assert!(
            prog_val(p_real_jar) > prog_val(p_wrong_jar),
            "Codex #2: 6-1 A1 must keep earning progress past p1 empty jar (328) toward p2 Key Jar (568)"
        );
        a61.encode_ram_into(&r61, &p61, 20, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[0] > 0.0,
            "Codex #2: 6-1 A1 at x=560 must point RIGHT to p2 Key Jar (568), not left to p1 jar; got {:?}",
            &obs.self_goal[..2]
        );
        // Enter 6-1 A3 (V 3p pointer-jar Key room).
        let mut r61a3 = make_ram(15, 3, false, 3, 128, 48);
        r61a3[0x04ee] = 2;
        let _ = a61.update_from_ram(&r61a3, &p61, 30);
        a61.encode_ram_into(&r61a3, &p61, 30, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[1] < -0.1,
            "Codex #2: 6-1 A3 before Key pickup must point DOWN to Key at (104, 392)"
        );
        set_pos(&mut r61a3, 104, 392);
        let p_61_down = a61.update_from_ram(&r61a3, &p61, 40);
        assert!(prog_val(p_61_down) > prog_val(p_real_jar));
        r61a3[0x009c] = 1;
        r61a3[0x042d] = 0;
        r61a3[0x0051] = 1;
        r61a3[0x0090] = 0x3d;
        let p_61_key = a61.update_from_ram(&r61a3, &p61, 50);
        a61.encode_ram_into(&r61a3, &p61, 50, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[1] > 0.1,
            "Codex #2: 6-1 A3 after Key pickup must point UP out of jar"
        );
        set_pos(&mut r61a3, 104, 48);
        let p_61_up = a61.update_from_ram(&r61a3, &p61, 60);
        assert!(prog_val(p_61_up) > prog_val(p_61_key));

        // 5b. Single-door 1-page Key room (1-3 A1): holding Key points back to the exit door, NOT ceiling!
        let mut ram = make_ram(2, 1, false, 1, 128, 184);
        let mut prg_ram = [0_u8; 8192];
        prg_ram[11 * 16 + 8] = 0x51; // single bottom door at (136, 184)
        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_3);
        adapter.reset_from_ram(&ram, &prg_ram);
        // Move up to grab Key at (128, 80) -> once holding Key, goal must point DOWN to bottom door!
        set_pos(&mut ram, 128, 80);
        ram[0x009c] = 1;
        ram[0x042d] = 0;
        ram[0x0051] = 1;
        ram[0x0090] = 0x3d;
        let _ = adapter.update_from_ram(&ram, &prg_ram, 20);
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&ram, &prg_ram, 20, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[1] < -0.1,
            "C5: single-door Key room (1-3 A1) must point DOWN to exit door, not up to ceiling; got {:?}",
            &obs.self_goal[..2]
        );

        // 5c. C6 + C7 + Codex #1: 1-2 A0 (p3 Key Jar x=1016, p4 Locked Door x=1240, p7 exit x=1992)
        //     -> A1 (`p0 -> p3`) -> A0@p6 -> backtrack into A1@p3 -> walk backward `p3 -> p0`!
        let mut ram = make_ram(1, 0, true, 8, 64, 184);
        let mut prg_ram = [0_u8; 8192];
        prg_ram[3 * 0xf0 + 11 * 16 + 15] = 0x6f; // p3 Key Jar (x=1016)
        prg_ram[4 * 0xf0 + 11 * 16 + 13] = 0x50; // p4 Locked Door (x=1240)
        prg_ram[7 * 0xf0 + 8 * 16 + 12] = 0x51; // p7 exit door (x=1992)
        let mut a1_prg = [0_u8; 8192];
        a1_prg[11 * 16 + 4] = 0x51; // A1 p0 entrance door (x=72)
        a1_prg[3 * 0xf0 + 11 * 16 + 8] = 0x51; // A1 p3 exit door (x=904)
        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_2);
        adapter.reset_from_ram(&ram, &prg_ram);
        // Walk to Key Jar p3 (x=1016): earns full leg 0 progress.
        set_pos(&mut ram, 1016, 184);
        let p_jar = adapter.update_from_ram(&ram, &prg_ram, 10);
        // C7: Overshooting Key Jar straight to Locked Door p4 (x=1240) without Key earns 0 extra!
        set_pos(&mut ram, 1240, 184);
        let p_overshoot = adapter.update_from_ram(&ram, &prg_ram, 20);
        assert_eq!(
            prog_val(p_overshoot),
            prog_val(p_jar),
            "C7: overshooting 1-2 A0 Key Jar to Locked Door without Key must earn 0 extra px"
        );
        // Return to p3, enter Key Jar A3 ($04EE=2), grab Key, re-enter A0@p3 holding Key ->
        // C6: walking p3 -> p4 with Key must earn new progress & reset stall!
        ram[0x0532] = 3;
        ram[0x04ee] = 2;
        ram[0x009c] = 1;
        ram[0x042d] = 0;
        ram[0x0051] = 1;
        ram[0x0090] = 0x3d;
        let p_key = adapter.update_from_ram(&ram, &prg_ram, 30);
        ram[0x0532] = 0;
        ram[0x04ee] = 0;
        set_pos(&mut ram, 1016, 184);
        let _ = adapter.update_from_ram(&ram, &prg_ram, 40);
        set_pos(&mut ram, 1240, 184);
        let p_at_locked = adapter.update_from_ram(&ram, &prg_ram, 50);
        assert!(
            prog_val(p_at_locked) > prog_val(p_key),
            "C6: carrying Key from p3 -> p4 in 1-2 A0 must advance progress"
        );
        // Unlock p4, cross A1 from p0 (x=72) -> p3 (x=904), enter A0@p6 (x=1584).
        ram[0x009c] = 0;
        ram[0x0051] = 0;
        ram[0x04b0] = 1; // KeyUsed
        ram[0x0532] = 1;
        ram[0x0533] = 0;
        ram[0x053f] = 3; // 4 pages in A1
        set_pos(&mut ram, 72, 184);
        let _ = adapter.update_from_ram(&ram, &a1_prg, 60);
        set_pos(&mut ram, 904, 184);
        let p_a1_end = adapter.update_from_ram(&ram, &a1_prg, 65);
        ram[0x0532] = 0;
        ram[0x0533] = 6;
        ram[0x053f] = 7;
        set_pos(&mut ram, 1584, 184);
        let p_return_p6 = adapter.update_from_ram(&ram, &prg_ram, 70);
        assert_eq!(prog_val(p_return_p6), prog_val(p_a1_end));

        // Codex #1: Backtrack from A0@p6 right back into A1@p3 and walk backward `p3 -> p0`!
        // Must earn ZERO extra progress and keep pointing RIGHT back to `p3` (not `p0`)!
        ram[0x0532] = 1;
        ram[0x0533] = 3;
        ram[0x053f] = 3;
        set_pos(&mut ram, 904, 184);
        let _ = adapter.update_from_ram(&ram, &a1_prg, 72);
        set_pos(&mut ram, 500, 184);
        let p_backtrack_mid = adapter.update_from_ram(&ram, &a1_prg, 74);
        set_pos(&mut ram, 72, 184);
        let p_backtrack_p0 = adapter.update_from_ram(&ram, &a1_prg, 76);
        assert_eq!(
            prog_val(p_backtrack_mid),
            prog_val(p_return_p6),
            "Codex #1: backtracking A1@p3 -> x=500 after unlock must earn 0 extra progress"
        );
        assert_eq!(
            prog_val(p_backtrack_p0),
            prog_val(p_return_p6),
            "Codex #1: backtracking A1@p3 -> p0 after unlock must earn 0 extra progress"
        );
        adapter
            .encode_ram_into(&ram, &a1_prg, 76, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[0] > 0.0,
            "Codex #1: after backtracking into A1@p3 -> p0, goal must still point RIGHT to p3 exit, got {:?}",
            &obs.self_goal[..2]
        );
        // Now return forward to A0@p6 -> p7: final leg still advances cleanly!
        ram[0x0532] = 0;
        ram[0x0533] = 6;
        ram[0x053f] = 7;
        set_pos(&mut ram, 1584, 184);
        let _ = adapter.update_from_ram(&ram, &prg_ram, 78);
        set_pos(&mut ram, 1992, 136);
        let p_exit_p7 = adapter.update_from_ram(&ram, &prg_ram, 80);
        assert!(
            prog_val(p_exit_p7) > prog_val(p_return_p6),
            "C6: post-unlock final leg p6 -> p7 in 1-2 A0 must advance progress"
        );
        // Subspace return mid-area must also preserve original initial_dist and continue advancing!
        let mut sram = make_ram(0, 0, true, 5, 64, 160);
        let sprg = [0_u8; 8192];
        let mut sadapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_1);
        sadapter.reset_from_ram(&sram, &sprg);
        set_pos(&mut sram, 700, 160);
        let p_pre_sub = sadapter.update_from_ram(&sram, &sprg, 10);
        sram[0x0628] = 2; // Enter Subspace
        let _ = sadapter.update_from_ram(&sram, &sprg, 20);
        sram[0x0628] = 0; // Exit Subspace back at x=700 (past midpoint!)
        let _ = sadapter.update_from_ram(&sram, &sprg, 30);
        set_pos(&mut sram, 1000, 160);
        let p_post_sub = sadapter.update_from_ram(&sram, &sprg, 40);
        assert!(
            prog_val(p_post_sub) > prog_val(p_pre_sub),
            "C6: exiting Subspace past midpoint must resume travel progress smoothly"
        );
    }

    // 6. M1 (Normal Birdo 0x1C death without $04B8 + live parity), Codex #8 (distinct 7-2 A2 Birdos
    //    & carried Key exclusion), M3 + Codex #10 (hidden Crystal/Key inside Birdo incl. frame-1 `$046E=0`),
    //    M4 + Codex #9 (both Egg 0x1E & Rock 0x22 incoming hazard vs `$042F` throw immunity),
    //    M5 + Codex #11 (mixed crowd preserves actual Key 0x3D, Door, Jar, Rocket), m1/m2/m3!
    {
        let mut ram = make_ram(0, 5, true, 3, 64, 160);
        let prg_ram = [0_u8; 8192];
        // M1: Normal Birdo (0x1C) dies (`EnemyState: 1 -> 2`) with `$04B8 == 0`.
        ram[0x0051] = 1;
        ram[0x0090] = 0x1c;
        ram[0x0029] = 160;
        ram[0x0033] = 160;
        ram[0x0465] = 2; // 3 hits
        // M3: Crystal Ball hidden inside live Birdo (`$046E = 0x07, $79 = 0`).
        ram[0x0051 + 1] = 1;
        ram[0x0090 + 1] = 0x44;
        ram[0x0029 + 1] = 160;
        ram[0x0033 + 1] = 174;
        ram[0x046e + 1] = 0x07;
        ram[0x0079 + 1] = 0;
        // M4 + Codex #9: incoming Birdo Egg (`0x1E`) AND incoming Clawgrip Rock (`0x22`), `$042F == 0`.
        ram[0x0051 + 2] = 1;
        ram[0x0090 + 2] = 0x1e;
        ram[0x0029 + 2] = 120;
        ram[0x0033 + 2] = 160;
        ram[0x046e + 2] = 0x40;
        ram[0x0051 + 4] = 1;
        ram[0x0090 + 4] = 0x22;
        ram[0x0029 + 4] = 140;
        ram[0x0033 + 4] = 160;
        ram[0x046e + 4] = 0x40;
        // m1: Decorative entrance HawkmouthRight (`0x42`) at x=16 -> must NOT emit ClockExit!
        ram[0x0051 + 3] = 1;
        ram[0x0090 + 3] = 0x42;
        ram[0x0029 + 3] = 16;
        ram[0x0033 + 3] = 112;

        let mut adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_1);
        let mut live_adapter = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_1);
        adapter.reset_from_ram(&ram, &prg_ram);
        live_adapter.reset_from_ram(&ram, &prg_ram);
        let mut obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&ram, &prg_ram, 1, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            !obs.objects.iter().any(|r| {
                r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5 && r[HAZARD_ENABLED_COL] < 0.5
            }),
            "M3/m1: hidden Crystal inside Birdo and entrance 0x42 must NOT emit safe ClockExit"
        );
        assert_eq!(
            obs.objects
                .iter()
                .filter(|r| {
                    r[0] > 0.5
                        && r[ObjectKind::OtherSolid as usize] > 0.5
                        && r[HAZARD_ENABLED_COL] > 0.5
                })
                .count(),
            2,
            "M4/Codex #9: both incoming Egg (0x1E) and incoming Rock (0x22) must emit hazard_enabled OtherSolid"
        );
        // Codex #9: Setting throw immunity `$042F = 10` on both suppresses player-hazard reporting!
        ram[0x042f + 2] = 10;
        ram[0x042f + 4] = 10;
        adapter
            .encode_ram_into(&ram, &prg_ram, 2, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert_eq!(
            obs.objects
                .iter()
                .filter(|r| {
                    r[0] > 0.5
                        && r[ObjectKind::OtherSolid as usize] > 0.5
                        && r[HAZARD_ENABLED_COL] > 0.5
                })
                .count(),
            0,
            "Codex #9: player-thrown Egg and Rock ($042F in 1..=31) must NOT report hazard_enabled=1"
        );
        ram[0x042f + 2] = 0;
        ram[0x042f + 4] = 0;

        let p_b0 = adapter.update_from_ram(&ram, &prg_ram, 10);
        live_adapter.sync_live_area_from_ram(&ram, &prg_ram);
        ram[0x0465] = 0; // 1 hit left
        let p_b2 = adapter.update_from_ram(&ram, &prg_ram, 20);
        live_adapter.sync_live_area_from_ram(&ram, &prg_ram);
        assert!(prog_val(p_b2) > prog_val(p_b0));
        // 3rd hit kills Birdo: EnemyState=2, $04B8 stays 0, Crystal drops ($046E=0, $79=1)!
        ram[0x0051] = 2; // DEAD
        ram[0x04b8] = 0; // Authentic: normal Birdo NEVER sets $04B8!
        ram[0x046e + 1] = 0;
        ram[0x0079 + 1] = 1;
        let p_bdead = adapter.update_from_ram(&ram, &prg_ram, 30);
        live_adapter.sync_live_area_from_ram(&ram, &prg_ram);
        assert!(
            prog_val(p_bdead) > prog_val(p_b2),
            "M1: normal Birdo death (EnemyState=2, $04B8=0) must award final HP + boss beaten bonus"
        );
        let mut live_obs = CreatureObservation::default();
        adapter
            .encode_ram_into(&ram, &prg_ram, 30, Smb2Controls::default(), &mut obs)
            .unwrap();
        live_adapter
            .encode_ram_into(&ram, &prg_ram, 30, Smb2Controls::default(), &mut live_obs)
            .unwrap();
        assert_eq!(
            obs.smb2_extras[10], 1.0,
            "M1: beaten normal Birdo must set boss_beaten=1"
        );
        assert_eq!(
            live_obs.smb2_extras, obs.smb2_extras,
            "Codex #6: live client must report identical boss_beaten=1 after normal Birdo death"
        );
        assert!(
            obs.objects.iter().any(|r| {
                r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5 && r[HAZARD_ENABLED_COL] < 0.5
            }),
            "M3: dropped Crystal ($79=1) must now emit safe ClockExit"
        );

        // Codex #8 + #10: 7-2 A2 has two separate Birdos (p5 at x=1456, p7 at x=1968),
        // frame-1 hidden Key (`$79=0, $046E=0`) next to live Birdo must be suppressed,
        // and carrying a Key must not falsely mark a live Birdo dead!
        let mut b72 = make_ram(19, 2, true, 10, 1400, 160);
        b72[0x04be] = 5; // cam_x = 1280
        b72[0x0051] = 1;
        b72[0x0090] = 0x1c; // Birdo #1 at p5 (x=1456)
        b72[0x0015] = 5;
        b72[0x0029] = 176;
        b72[0x0033] = 160;
        b72[0x0465] = 2;
        let mut a72 = Smb2Adapter::new(NesSmb2CoursePattern::Smb2LateGame);
        a72.reset_from_ram(&b72, &prg_ram);
        let _ = a72.update_from_ram(&b72, &prg_ram, 10);
        b72[0x0051] = 2; // Birdo #1 dies
        let p_b1_done = a72.update_from_ram(&b72, &prg_ram, 20);
        // Now enter p7 with Birdo #2 (x=1968) AND frame-1 hidden Key (`$79=0, $046E=0`)!
        set_pos(&mut b72, 1920, 136);
        b72[0x04be] = 7; // cam_x = 1792
        b72[0x0051] = 1;
        b72[0x0090] = 0x1c; // Birdo #2 at p7
        b72[0x0015] = 7;
        b72[0x0029] = 176;
        b72[0x0033] = 136;
        b72[0x0465] = 2;
        b72[0x0051 + 1] = 1;
        b72[0x0090 + 1] = 0x3d; // Frame-1 hidden Key: $79=0 AND $046E=0!
        b72[0x0015 + 1] = 7;
        b72[0x0029 + 1] = 176;
        b72[0x0033 + 1] = 136;
        b72[0x046e + 1] = 0x00;
        b72[0x0079 + 1] = 0x00;
        let p_b2_start = a72.update_from_ram(&b72, &prg_ram, 30);
        a72.encode_ram_into(&b72, &prg_ram, 30, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert_eq!(
            obs.smb2_extras[9], 1.0,
            "Codex #8: Birdo #2 in 7-2 A2 must be active"
        );
        assert_eq!(
            obs.smb2_extras[10], 0.0,
            "Codex #8: Birdo #2 in 7-2 A2 must NOT appear simultaneously beaten from Birdo #1"
        );
        assert!(
            !obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::Planet as usize] > 0.5),
            "Codex #10: frame-1 hidden Key ($79=0, $046E=0) alongside live Birdo must be suppressed"
        );
        // Damaging and killing Birdo #2 must earn fresh boss HP & defeat credit!
        b72[0x0465] = 0;
        let p_b2_hurt = a72.update_from_ram(&b72, &prg_ram, 40);
        assert!(
            prog_val(p_b2_hurt) > prog_val(p_b2_start),
            "Codex #8: damaging Birdo #2 after beating Birdo #1 must earn fresh boss HP progress"
        );
        b72[0x0051] = 2;
        b72[0x0079 + 1] = 1; // Key dropped!
        let p_b2_dead = a72.update_from_ram(&b72, &prg_ram, 50);
        assert!(
            prog_val(p_b2_dead) > prog_val(p_b2_hurt) && prog_val(p_b2_dead) > prog_val(p_b1_done),
            "Codex #8: killing Birdo #2 must award fresh boss defeat credit"
        );
        a72.encode_ram_into(&b72, &prg_ram, 50, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::Planet as usize] > 0.5),
            "Codex #10: dropped Key ($79=1) must appear as Planet"
        );
        // Also verify carrying an unrelated Key does NOT mark a live/unbeaten Birdo dead when
        // Birdo briefly despawns (EnemyState=0)!
        let mut carried_ram = make_ram(0, 5, true, 3, 64, 160);
        carried_ram[0x0051] = 1;
        carried_ram[0x0090] = 0x1c;
        carried_ram[0x0029] = 160;
        carried_ram[0x0033] = 160;
        carried_ram[0x0465] = 2;
        let mut ca = Smb2Adapter::new(NesSmb2CoursePattern::Smb2_1_1);
        ca.reset_from_ram(&carried_ram, &prg_ram);
        let p_cb0 = ca.update_from_ram(&carried_ram, &prg_ram, 10);
        carried_ram[0x0051] = 0; // Birdo temporarily despawned
        carried_ram[0x009c] = 1; // Player carrying a Key in slot 1
        carried_ram[0x042d] = 1;
        carried_ram[0x0051 + 1] = 1;
        carried_ram[0x0090 + 1] = 0x3d;
        carried_ram[0x0079 + 1] = 1;
        let p_cb_carried = ca.update_from_ram(&carried_ram, &prg_ram, 20);
        assert_eq!(
            prog_val(p_cb_carried) - prog_val(p_cb0),
            (192 * 1000) / 512, // ONLY the one-time Key pickup bonus (192/512 = 375), NOT Birdo's defeat!
            "Codex #8: carrying a Key must NOT falsely credit Birdo death when Birdo despawns"
        );

        // M5 + Codex #11: Mixed crowd (7 live hazards + 24 grass + 16 vines + farther Door, Jar,
        // Rocket, AND actual Key `0x3D`) must preserve ALL objectives without eviction!
        let mut cram = make_ram(0, 0, true, 1, 32, 160);
        let mut cprg = [0_u8; 8192];
        for r in 6..9 {
            for c in 0..8 {
                cprg[r * 16 + c] = 0x44; // 24 pullable grass tiles
            }
        }
        for r in 9..11 {
            for c in 0..8 {
                cprg[r * 16 + c] = 0x80; // 16 climbable vine tiles
            }
        }
        cprg[10 * 16 + 13] = 0x51; // farther Door
        cprg[10 * 16 + 14] = 0x6f; // farther Pointer Jar
        for s in 0..7 {
            cram[0x0051 + s] = 1;
            cram[0x0090 + s] = 0x06; // Pokey top-damage hazard
            cram[0x0029 + s] = 48 + (s as u8) * 10;
            cram[0x0033 + s] = 160;
            cram[0x046e + s] = 0x01;
        }
        cram[0x0051 + 7] = 1;
        cram[0x0090 + 7] = 0x38; // m3: Rocket
        cram[0x0029 + 7] = 224;
        cram[0x0033 + 7] = 144;
        cram[0x0051 + 8] = 1;
        cram[0x0090 + 8] = 0x3d; // Actual Key (`0x3D`)!
        cram[0x0029 + 8] = 232;
        cram[0x0033 + 8] = 144;
        adapter.reset_from_ram(&cram, &cprg);
        adapter
            .encode_ram_into(&cram, &cprg, 1, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            obs.objects
                .iter()
                .filter(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5)
                .count()
                >= 2,
            "M5/m3: farther Door and Rocket must both survive mixed crowd as ClockExit"
        );
        assert!(
            obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::ClockEntrance as usize] > 0.5),
            "M5: farther Pointer Jar must survive mixed crowd"
        );
        assert!(
            obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::Planet as usize] > 0.5),
            "Codex #11: actual farther Key (0x3D) must survive mixed hazard+grass+vine crowd"
        );

        // m2: Subspace Warp Jar (`0x74` when `InSubspaceOrJar == 2`) must NOT emit ClockEntrance!
        let mut sub_ram = make_ram(1, 0, true, 1, 64, 160);
        sub_ram[0x0628] = 2; // In Subspace
        sub_ram[0x0700 + 10 * 16 + 8] = 0x74; // Subspace Warp Jar
        adapter
            .encode_ram_into(&sub_ram, &prg_ram, 1, Smb2Controls::default(), &mut obs)
            .unwrap();
        assert!(
            !obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::ClockEntrance as usize] > 0.5),
            "m2: Subspace Warp Jar 0x74 must NOT be advertised as friendly ClockEntrance"
        );
        let _ = ClockDuckOutcome::Exited;
    }
}

#[test]
#[ignore = "Requires external local US NTSC smb2.nes ROM"]
fn smb2_real_rom_endings_key_rooms_and_bosses() {
    use super::NesGameAdapter;
    use engine_common::NesSmb2CoursePattern;
    use engine_nes::{AudioOutput, MachineConfig, NesMachine, VideoOutput};
    use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind};

    let rom = smb2::resolve_rom().expect("local US NTSC smb2.nes required");
    let boot_pattern = |pattern: NesSmb2CoursePattern, seed: u64| {
        let mut m = NesMachine::power_on(
            (*rom).clone(),
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );
        let mut a = Smb2Adapter::new(pattern);
        a.boot_to_gameplay(&mut m, seed, 0).unwrap();
        a.reset_episode_tracker(&m);
        (m, a)
    };

    // 1. Real 1-2 opening: HawkmouthRight (`0x42`) is decorative entrance on screen 0, NOT ClockExit (m1).
    {
        let (m, a) = boot_pattern(NesSmb2CoursePattern::Smb2_1_2, 1);
        let has_entrance_hawk =
            (0..9).any(|s| m.bus().ram()[0x0051 + s] == 1 && m.bus().ram()[0x0090 + s] == 0x42);
        assert!(
            has_entrance_hawk,
            "real 1-2 opening must have active decorative entrance HawkmouthRight (0x42)"
        );
        let mut obs = CreatureObservation::default();
        a.observe_into(&m, 1, a.default_action(), &mut obs).unwrap();
        assert!(
            !obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5),
            "m1: real 1-2 opening must not emit entrance HawkmouthRight 0x42 as ClockExit"
        );
    }

    // 2. Real 1-2 A0 (C7): targets p3 Key Jar (x=1016) BEFORE p4 Locked Door (x=1240),
    //    so overshooting p3 to p4 without Key earns 0 extra progress!
    {
        let (mut m, mut a) = boot_pattern(NesSmb2CoursePattern::Smb2_1_2, 1);
        let set_x = |m: &mut NesMachine, wx: u16, wy: u16| {
            let ram = m.bus_mut().ram_mut();
            ram[0x0014] = (wx >> 8) as u8;
            ram[0x0028] = wx as u8;
            ram[0x001e] = (wy >> 8) as u8;
            ram[0x0032] = wy as u8;
        };
        set_x(&mut m, 1016, 184);
        let p_jar = a.update_after_step(&m, 10, a.default_action());
        set_x(&mut m, 1240, 184);
        let p_past = a.update_after_step(&m, 20, a.default_action());
        assert_eq!(
            (p_past.crossings, p_past.crossing_milli),
            (p_jar.crossings, p_jar.crossing_milli),
            "C7: real 1-2 A0 overshooting Key Jar to Locked Door without Key must earn 0 extra"
        );
    }

    // 3. Real 3-2 A0 (C2): surface spawn must point RIGHT across pages 1..8, NOT down/left to buried p0 door!
    {
        // Find a seed on Smb2World3 that boots level 7 (3-2).
        let seed_3_2 = (0..1000_u64)
            .find(|&s| NesSmb2CoursePattern::Smb2World3.start_level_index(s) == 7)
            .expect("seed for 3-2");
        let (mut m, mut a) = boot_pattern(NesSmb2CoursePattern::Smb2World3, seed_3_2);
        assert_eq!(m.bus().ram()[0x0531], 7);
        let mut obs = CreatureObservation::default();
        a.observe_into(&m, 1, a.default_action(), &mut obs).unwrap();
        assert!(
            obs.self_goal[0] > 0.0,
            "C2: real 3-2 A0 surface spawn must point RIGHT, got {:?}",
            &obs.self_goal[..2]
        );
        // Move right to page 4 (x=1024): must earn strong forward progress and still point RIGHT!
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x0014] = 4;
            ram[0x0028] = 0;
        }
        let p_mid = a.update_after_step(&m, 10, a.default_action());
        assert!(
            p_mid.crossings >= 1,
            "C2: real 3-2 A0 surface travel to page 4 must earn >= 1 crossing, got {p_mid:?}"
        );
        a.observe_into(&m, 10, a.default_action(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[0] > 0.0,
            "C2: real 3-2 A0 at page 4 must keep pointing RIGHT, not back to buried p0 door"
        );
    }

    // 4. Real 3-2 A1 underground (`p7 -> p1` vine) & 3-2 A2 leftward Hawkmouth spawn smoothness
    //    (Codex #4 + #5), using native SMB2 area transition (`$04EC = 2, $0534 = 1`).
    {
        use engine_nes::{ControllerButtons, FrameInput};

        let load_area = |m: &mut NesMachine,
                         area: u8,
                         entry_page: u8,
                         transition_type: u8,
                         seq: &mut u64| {
            {
                let ram = m.bus_mut().ram_mut();
                let level = ram[0x0531];
                // `$E4BA -> $F6A1` reads the destination `(level, (area << 4) | entry_page)`
                // from `$051D[2 * $0535]` and runs SMB2's full native area loader.
                ram[0x051d] = level;
                ram[0x051e] = (area << 4) | (entry_page & 0x0f);
                ram[0x0535] = 0;
                ram[0x0534] = transition_type;
                ram[0x04ae] = 0;
                ram[0x0627] = 1; // DoAreaTransition
            }
            for _ in 0..240 {
                let input = FrameInput::new(*seq, [ControllerButtons::NONE; 2]);
                *seq += 1;
                m.run_frame_with_input(input).unwrap();
                let r = m.bus().ram();
                if r[0x0532] == area
                    && r[0x0627] == 0
                    && r[0x04ec] == 0
                    && r[0x0100] == 0xc0
                    && r[0x04ae] != 0
                {
                    return;
                }
            }
            panic!(
                "SMB2 did not finish native area transition to area={area} page={entry_page} (ram: area={} do_tr={} mode={} init={} irq={:#x})",
                m.bus().ram()[0x0532],
                m.bus().ram()[0x0627],
                m.bus().ram()[0x04ec],
                m.bus().ram()[0x04ae],
                m.bus().ram()[0x0100]
            );
        };

        let seed_3_2 = (0..1000_u64)
            .find(|&s| NesSmb2CoursePattern::Smb2World3.start_level_index(s) == 7)
            .expect("seed for 3-2");
        let (mut m, mut a) = boot_pattern(NesSmb2CoursePattern::Smb2World3, seed_3_2);
        let mut seq = 10_000_u64;

        // 4a. 3-2 A1@p7: real underground room loaded natively by ROM (TransitionType=0 vine/drop)!
        load_area(&mut m, 1, 7, 0, &mut seq);
        let p_a1_start = a.update_after_step(&m, 10, a.default_action());
        let mut obs = CreatureObservation::default();
        a.observe_into(&m, 10, a.default_action(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[0] < 0.0,
            "Codex #4: real 3-2 A1@p7 must point LEFT toward p1 vine, got {:?}",
            &obs.self_goal[..2]
        );
        // Walk left with native controller input on real ROM -> must earn progress!
        for t in 11..130_u64 {
            let input = FrameInput::new(seq, [ControllerButtons::LEFT, ControllerButtons::NONE]);
            seq += 1;
            m.run_frame_with_input(input).unwrap();
            let _ = a.update_after_step(&m, t, a.default_action());
        }
        let p_a1_left = a.update_after_step(&m, 130, a.default_action());
        assert!(
            p_a1_left.crossings * 1000 + p_a1_left.crossing_milli
                > p_a1_start.crossings * 1000 + p_a1_start.crossing_milli,
            "Codex #4: native LEFT input in real 3-2 A1@p7 must earn forward progress"
        );

        // 4b. 3-2 A2@p3: leftward Birdo/Hawkmouth room loaded natively by ROM on a fresh 3-2 boot!
        // Place player at p3(3,4) door exit (x=816, y=64), then walk left with native LEFT until
        // HawkmouthLeft (0x43) spawns natively -> verify no single-frame +161 px jump!
        let (mut m32_a2, mut a32_a2) = boot_pattern(NesSmb2CoursePattern::Smb2World3, seed_3_2);
        load_area(&mut m32_a2, 2, 3, 1, &mut seq);
        {
            let ram = m32_a2.bus_mut().ram_mut();
            ram[0x0014] = (816 >> 8) as u8;
            ram[0x0028] = (816 & 0xff) as u8;
            ram[0x001e] = 0;
            ram[0x0032] = 64;
        }
        a32_a2.reset_episode_tracker(&m32_a2);
        let mut prev_prog = a32_a2.update_after_step(&m32_a2, 200, a32_a2.default_action());
        let mut saw_hawk = false;
        let mut max_frame_jump = 0_u32;
        for t in 201..420_u64 {
            let input = FrameInput::new(seq, [ControllerButtons::LEFT, ControllerButtons::NONE]);
            seq += 1;
            m32_a2.run_frame_with_input(input).unwrap();
            let cur = a32_a2.update_after_step(&m32_a2, t, a32_a2.default_action());
            let prev_v = prev_prog.crossings * 1000 + prev_prog.crossing_milli;
            let cur_v = cur.crossings * 1000 + cur.crossing_milli;
            let delta = cur_v.saturating_sub(prev_v);
            if delta > max_frame_jump {
                max_frame_jump = delta;
            }
            if (0..9).any(|s| {
                m32_a2.bus().ram()[0x0051 + s] == 1 && m32_a2.bus().ram()[0x0090 + s] == 0x43
            }) {
                saw_hawk = true;
                break;
            }
            prev_prog = cur;
        }
        assert!(
            saw_hawk,
            "Codex #5: walking left in real 3-2 A2@p3 must spawn HawkmouthLeft (0x43) (x={}, y={}, area={}, enemies={:?})",
            ((usize::from(m32_a2.bus().ram()[0x0014]) << 8)
                | usize::from(m32_a2.bus().ram()[0x0028])),
            m32_a2.bus().ram()[0x0032],
            m32_a2.bus().ram()[0x0532],
            (0..9)
                .map(|s| (
                    m32_a2.bus().ram()[0x0051 + s],
                    m32_a2.bus().ram()[0x0090 + s]
                ))
                .collect::<Vec<_>>()
        );
        assert!(
            max_frame_jump < 50,
            "Codex #5: real 3-2 A2 Hawkmouth spawn must not jump progress (max_frame_jump={max_frame_jump})"
        );

        // 4c. Real 6-1 A1 (`level = 15, area = 1`): must target p2 Key Jar (x=568), NOT p1 empty jar (x=328)!
        let seed_6_1 = (0..1000_u64)
            .find(|&s| NesSmb2CoursePattern::Smb2LateGame.start_level_index(s) == 15)
            .expect("seed for 6-1");
        let (mut m61, mut a61) = boot_pattern(NesSmb2CoursePattern::Smb2LateGame, seed_6_1);
        assert_eq!(m61.bus().ram()[0x0531], 15);
        load_area(&mut m61, 1, 0, 1, &mut seq);
        {
            let ram = m61.bus_mut().ram_mut();
            ram[0x0014] = (560 >> 8) as u8;
            ram[0x0028] = (560 & 0xff) as u8;
        }
        let _ = a61.update_after_step(&m61, 10, a61.default_action());
        a61.observe_into(&m61, 10, a61.default_action(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[0] > 0.0,
            "Codex #2: real 6-1 A1 at x=560 must point RIGHT to p2 Key Jar (568), not left to p1 jar; got {:?}",
            &obs.self_goal[..2]
        );

        // 4d. Real 7-2 A4@p1 (`level = 19, area = 4`): must point RIGHT to p3 Key-room door (x=888)!
        let seed_7_2 = (0..1000_u64)
            .find(|&s| NesSmb2CoursePattern::Smb2LateGame.start_level_index(s) == 19)
            .expect("seed for 7-2");
        let (mut m72, mut a72) = boot_pattern(NesSmb2CoursePattern::Smb2LateGame, seed_7_2);
        assert_eq!(m72.bus().ram()[0x0531], 19);
        load_area(&mut m72, 4, 1, 1, &mut seq);
        let _ = a72.update_after_step(&m72, 10, a72.default_action());
        a72.observe_into(&m72, 10, a72.default_action(), &mut obs)
            .unwrap();
        assert!(
            obs.self_goal[0] > 0.0,
            "Codex #3: real 7-2 A4@p1 before Key must point RIGHT to p3 Key-room door, got {:?}",
            &obs.self_goal[..2]
        );
    }
}

#[test]
fn smb3_endings_cutscenes_portals_bowser_and_detours() {
    use super::{
        NesGameAdapter,
        smb3::{
            self, Smb3Adapter, Smb3RoomDirection, build_smb3_observation,
            build_smb3_observation_tracked, is_smb3_gameplay_active, is_smb3_victory_stall_paused,
        },
    };
    use crate::creature_task::CreatureAction;
    use engine_common::{ClockDuckOutcome, NesSmb3CoursePattern, brain_controls::Smb3Controls};
    use engine_nes::{MachineConfig, NesMachine};
    use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind};

    const HAZARD_ENABLED_COL: usize = 1 + ObjectKind::ClockExit as usize + 9;
    const ACTIVE_FRAME_COL: usize = HAZARD_ENABLED_COL + 1;

    // Build a synthetic Mapper 4 SMB3 cartridge carrying the verified Bank 8 `$BC35`
    // pipe-flags table (`[00,00,80,00,00,00,00,C0,40,00,C0,00,C0,80]`) and Bank 3 `$A120`
    // stomp-immunity bit `$20` on Chest `$52` (`id 0x52 -> bank 3, local 0x0A`).
    let make_machine = || {
        let mut rom = vec![0_u8; 16 + 256 * 1024 + 128 * 1024];
        rom[0..4].copy_from_slice(b"NES\x1a");
        rom[4] = 16; // 256 KiB PRG
        rom[5] = 16; // 128 KiB CHR
        rom[6] = 0x40; // Mapper 4 (MMC3)
        let bank8_pipe_flags = 16 + 8 * 0x2000 + 0x1c35;
        rom[bank8_pipe_flags..bank8_pipe_flags + 14].copy_from_slice(&[
            0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x40, 0x00, 0xc0, 0x00, 0xc0, 0x80,
        ]);
        // Bank 3 object attribute for Chest $52 (slot 0x52 - 0x48 = 0x0A): mark unstompable $20.
        rom[16 + 3 * 0x2000 + 0x0120 + (0x52 - 0x48)] = 0xa5;
        let mut machine = NesMachine::from_ines(&rom, MachineConfig::default()).unwrap();
        machine.bus_mut().cartridge_mut().cpu_write(0xa001, 0x80);
        // Set quadrant solidity thresholds (`$7E94`): `$80..=$BF` solid_all, `$42/$43` non-solid.
        for q in 0..4 {
            let thresh = if q == 2 { 0x80 } else { 0xff };
            machine
                .bus_mut()
                .cartridge_mut()
                .cpu_write(0x7e94 + q as u16, thresh);
            machine
                .bus_mut()
                .cartridge_mut()
                .cpu_write(0x7e98 + q as u16, thresh);
        }
        let ram = machine.bus_mut().ram_mut();
        ram[0x070a] = 1; // Plains action tileset
        ram[0x0100] = 0xc0; // Active gameplay
        ram[0x00eb] = 1; // Player_Spawned
        ram[0x0736] = 4; // Lives
        ram[0x0061] = 0x10;
        ram[0x0062] = 0xa0;
        ram[0x0065] = 0x20;
        ram[0x0066] = 0xc0;
        ram[0x0022] = 10; // Horz_Scroll_Max = screen 10 (x = 2560)
        ram[0x0075] = 0;
        ram[0x0090] = 40;
        ram[0x0087] = 1;
        ram[0x00a2] = 0x80; // wy = 384 (row 24, grounded above row 26 floor)
        machine
    };
    let set_x = |m: &mut NesMachine, x: u16| {
        let ram = m.bus_mut().ram_mut();
        ram[0x0075] = (x >> 8) as u8;
        ram[0x0090] = x as u8;
        ram[0x0012] = ((x.saturating_sub(120)) >> 8) as u8;
        ram[0x00fd] = (x.saturating_sub(120)) as u8;
    };
    let write_h_tile = |m: &mut NesMachine, col: usize, row: usize, tile: u8| {
        let scr = col / 16;
        let lc = col % 16;
        let off = scr * 0x1b0 + row * 16 + lc;
        m.bus_mut()
            .cartridge_mut()
            .cpu_write(0x6000 + off as u16, tile);
    };

    // 1. Goal Roulette Card ($41) X-clamp: running under $41 into the right wall earns 0 extra
    //    distance and triggers stall TimedOut.
    {
        let mut m = make_machine();
        let mut adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3_1_1, 1);
        adapter.reset_episode_tracker(&m);
        // Spawn Goal Card $41 at x=2688 (screen 10, col 8), y=336 (row 21).
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x0661] = 2;
            ram[0x0671] = 0x41;
            ram[0x0076] = (2688 >> 8) as u8;
            ram[0x0091] = (2688 & 0xff) as u8;
            ram[0x0088] = 1;
            ram[0x00a3] = 0x50;
        }
        set_x(&mut m, 2672); // exact clamp edge ox - 16
        let at_card = adapter.update_after_step(&m, 1, CreatureAction::default());
        assert_eq!(at_card.outcome, None);
        // Verify tick_sample().goal matches $41 position (not +192 ahead).
        let sample = adapter.tick_sample(&m).expect("tick sample");
        assert!(
            (sample.goal.x - (2688.0 + 8.0)).abs() < 1.0,
            "tick_sample().goal must point to Obj $41, got {:?}",
            sample.goal
        );
        // Run straight under $41 to right wall (x=2792) -> 0 extra progress, stalls out!
        let mut stalled = false;
        for t in 2..=400_u64 {
            let x = (2672 + (t as u16)).min(2792);
            set_x(&mut m, x);
            let p = adapter.update_after_step(&m, t, CreatureAction::default());
            assert_eq!(
                (p.crossings, p.crossing_milli, p.cleared),
                (at_card.crossings, at_card.crossing_milli, at_card.cleared),
                "running past Obj $41 to x={x} must earn 0 extra progress"
            );
            if p.outcome == Some(ClockDuckOutcome::TimedOut) {
                stalled = true;
                break;
            }
        }
        assert!(
            stalled,
            "running past Obj $41 without grabbing it must stall out"
        );
    }

    // 2. Victory celebration cutscenes pause stall_ticks across all four SMB3 clear types
    //    (Goal Card 3-card match > 480f, Boom Boom + Orb > 480f, Airship Wand > 750f,
    //    Treasure Chest > 400f), plus guaranteed-clear cutscene at max_ticks() credits Exited.
    {
        // 2a. Airship Koopaling fleeing ($07BD=1: still controllable, stall paused) + Wand grabbed
        //     ($07BD=3: locked & stall paused) for 850 frames (>600).
        //     Also verify B1: `$7CF1 != 0` with Airship generator `$0566 == 5` must NOT lock controls
        //     or award a false clear at max_ticks()!
        let mut m = make_machine();
        m.bus_mut().ram_mut()[0x070a] = 0x0a; // Airship tileset
        m.bus_mut().ram_mut()[0x0566] = 5; // Airship generator mode (NOT chest mode 7)
        m.bus_mut().cartridge_mut().cpu_write(0x7cf1, 1);
        let mut adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3World1Boss, 1);
        adapter.reset_episode_tracker(&m);
        assert!(
            is_smb3_gameplay_active(&m),
            "B1: Airship $0566==5 with $7CF1!=0 must stay active and controllable"
        );
        let not_cleared =
            adapter.update_after_step(&m, adapter.max_ticks(), CreatureAction::default());
        assert_eq!(
            not_cleared.outcome,
            Some(ClockDuckOutcome::TimedOut),
            "B1: Airship $0566==5 with $7CF1!=0 must NEVER false-clear at max_ticks()"
        );
        // Chest mode $0566 == 7 with $7CF1 != 0 IS a guaranteed clear cutscene!
        let mut m_chest = make_machine();
        m_chest.bus_mut().ram_mut()[0x0566] = 7;
        m_chest.bus_mut().cartridge_mut().cpu_write(0x7cf1, 0x40);
        let mut a_chest = Smb3Adapter::new(NesSmb3CoursePattern::Smb3Worlds7To8, 1);
        a_chest.reset_episode_tracker(&m_chest);
        assert!(!is_smb3_gameplay_active(&m_chest));
        assert_eq!(
            a_chest
                .update_after_step(&m_chest, a_chest.max_ticks(), CreatureAction::default())
                .outcome,
            Some(ClockDuckOutcome::Exited)
        );

        let mut m = make_machine();
        m.bus_mut().ram_mut()[0x070a] = 0x0a; // Airship tileset
        let mut adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3World1Boss, 1);
        adapter.reset_episode_tracker(&m);
        m.bus_mut().ram_mut()[0x07bd] = 1; // Koopaling fleeing: controllable, stall paused
        assert!(is_smb3_gameplay_active(&m));
        assert!(is_smb3_victory_stall_paused(&m));
        for t in 1..=120_u64 {
            let p = adapter.update_after_step(&m, t, CreatureAction::default());
            assert_eq!(
                p.outcome, None,
                "Airship fleeing tick {t} must not time out"
            );
        }
        m.bus_mut().ram_mut()[0x07bd] = 3; // Wand grabbed celebration
        assert!(!is_smb3_gameplay_active(&m));
        for t in 121..=970_u64 {
            let p = adapter.update_after_step(&m, t, CreatureAction::default());
            assert_eq!(
                p.outcome, None,
                "Airship Wand cutscene tick {t} must not time out"
            );
        }
        m.bus_mut().ram_mut()[0x0014] = 1;
        m.bus_mut().ram_mut()[0x0713] = 0;
        let cleared = adapter.update_after_step(&m, 971, CreatureAction::default());
        assert_eq!(cleared.outcome, Some(ClockDuckOutcome::Exited));

        // 2b. Boom Boom explosion ($9A=5, 140f: still controllable per N1, stall paused)
        //     + Orb grabbed ($4A $9A=1, 420f: locked & stall paused) > 480 stall ticks.
        let mut m = make_machine();
        m.bus_mut().ram_mut()[0x070a] = 0x02; // Fortress
        let mut adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3World1Boss, 1);
        adapter.reset_episode_tracker(&m);
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x0661] = 2;
            ram[0x0671] = 0x4b; // Boom Boom
            ram[0x009a] = 5; // exploding
        }
        assert!(
            is_smb3_gameplay_active(&m),
            "N1: Boom Boom explosion must keep controls active"
        );
        assert!(is_smb3_victory_stall_paused(&m));
        for t in 1..=140_u64 {
            assert_eq!(
                adapter
                    .update_after_step(&m, t, CreatureAction::default())
                    .outcome,
                None
            );
        }
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x0671] = 0x4a; // Orb
            ram[0x009a] = 1; // grabbed celebration
        }
        assert!(!is_smb3_gameplay_active(&m));
        for t in 141..=560_u64 {
            assert_eq!(
                adapter
                    .update_after_step(&m, t, CreatureAction::default())
                    .outcome,
                None,
                "Fortress Orb cutscene tick {t} must not stall out"
            );
        }
        // If max_ticks() expires mid-cutscene on the final stage, credit Exited!
        let at_cap = adapter.update_after_step(&m, adapter.max_ticks(), CreatureAction::default());
        assert_eq!(at_cap.outcome, Some(ClockDuckOutcome::Exited));

        // 2c. Goal Card 3-card match ($41 $D9=1, 520f > 480) must not stall out.
        let mut m = make_machine();
        let mut adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3_1_1, 1);
        adapter.reset_episode_tracker(&m);
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x0661] = 2;
            ram[0x0671] = 0x41;
            ram[0x00d9] = 1; // card grabbed
        }
        assert!(!is_smb3_gameplay_active(&m));
        for t in 1..=520_u64 {
            assert_eq!(
                adapter
                    .update_after_step(&m, t, CreatureAction::default())
                    .outcome,
                None
            );
        }
    }

    // 3. Enterable pipes & doors sensing, Bank 8 solidity preservation, end-screen portal clamp,
    //    and Treasure Chest ($52) as ClockExit (NOT unstompable Sun hazard).
    {
        let mut m = make_machine();
        m.bus_mut().ram_mut()[0x0560] = 0x08; // TileGroup 8: $BC35[8] = 0x40 ($BF sideways enterable)
        m.bus_mut().ram_mut()[0x0022] = 2; // Final screen starts at x = 512 (col 32)
        // Place enterable door $43 at col 34 row 25, solid vertical pipe $AD/$AE at cols 36..37 row 25,
        // and solid sideways pipe $BF at col 39 row 25.
        write_h_tile(&mut m, 34, 24, 0x43); // top door tile (deduped)
        write_h_tile(&mut m, 34, 25, 0x43); // bottom door tile
        write_h_tile(&mut m, 36, 25, 0xad);
        write_h_tile(&mut m, 37, 25, 0xae);
        write_h_tile(&mut m, 39, 25, 0xbf);
        set_x(&mut m, 520); // col 32 on final screen

        let mut adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3_1_1, 1);
        adapter.reset_episode_tracker(&m);
        let mut obs = CreatureObservation::default();
        adapter
            .observe_into(&m, 1, CreatureAction::default(), &mut obs)
            .unwrap();
        let portals: Vec<_> = obs
            .objects
            .iter()
            .filter(|r| {
                r[0] > 0.5
                    && r[ObjectKind::ClockExit as usize] > 0.5
                    && r[HAZARD_ENABLED_COL] < 0.5
                    && r[ACTIVE_FRAME_COL] < 0.5
            })
            .collect();
        assert_eq!(
            portals.len(),
            3,
            "door ($43 deduped), vertical pipe ($AD/$AE deduped), and $BF pipe must emit 3 ClockExit portals"
        );
        assert!(
            obs.geometry.cells.iter().any(|c| c[1] > 0.0),
            "enterable pipes must remain solid in tile geometry"
        );
        // End-screen portal drives goal to rightmost portal (col 39 $BF at x=632) and clamps at col*16-16 = 608.
        let sample = adapter.tick_sample(&m).expect("tick sample");
        assert!(
            (sample.goal.x - (39.0 * 16.0 + 8.0)).abs() < 1.0,
            "end-screen portal must drive tick_sample().goal, got {:?}",
            sample.goal
        );
        set_x(&mut m, 608);
        let p_clamp = adapter.update_after_step(&m, 2, CreatureAction::default());
        set_x(&mut m, 720);
        let p_past = adapter.update_after_step(&m, 3, CreatureAction::default());
        assert_eq!(
            (p_past.crossings, p_past.crossing_milli),
            (p_clamp.crossings, p_clamp.crossing_milli),
            "running past end-screen sideways pipe must earn 0 extra progress"
        );

        // N5: 32 closer coins around Mario must NEVER evict a farther enterable pipe portal!
        // Also verify solid pipe mouth blocks the +x depth ray while a non-enterable pipe ($80)
        // stays solid without emitting a ClockExit portal, and Bank 8 vertical sideways pipe
        // fallthrough ($9E / $B5 / flag-qualified $BF).
        {
            let mut m_crowd = make_machine();
            m_crowd.bus_mut().ram_mut()[0x0560] = 0x08;
            m_crowd.bus_mut().ram_mut()[0x0022] = 0; // N2: one-screen room ($0022 == 0)
            for row in 21..25 {
                for col in 1..9 {
                    write_h_tile(&mut m_crowd, col, row, 0x40); // 32 coins around Mario
                }
            }
            // Place enterable vertical pipe ($AD/$AE) at cols 11..12 row 24 (directly east of Mario)
            // and a non-enterable solid control tile ($80) at col 13 row 24.
            write_h_tile(&mut m_crowd, 11, 24, 0xad);
            write_h_tile(&mut m_crowd, 12, 24, 0xae);
            write_h_tile(&mut m_crowd, 13, 24, 0x80);
            set_x(&mut m_crowd, 64);
            m_crowd.bus_mut().ram_mut()[0x0087] = 1;
            m_crowd.bus_mut().ram_mut()[0x00a2] = 0x70;
            let mut obs_c = CreatureObservation::default();
            build_smb3_observation(&m_crowd, Smb3Controls::default(), &mut obs_c).unwrap();
            assert!(
                obs_c.objects.iter().any(|r| {
                    r[0] > 0.5
                        && r[ObjectKind::ClockExit as usize] > 0.5
                        && r[HAZARD_ENABLED_COL] < 0.5
                }),
                "N5: visible $AD/$AE pipe must survive 32 closer coins in final 32-slot objects"
            );
            assert!(
                obs_c.geometry.rays[0][0] > 0.5,
                "enterable pipe mouth $AD/$AE directly ahead must block +x depth ray"
            );
            assert!(
                obs_c.self_goal[0] > 0.0,
                "N2: one-screen room must target enterable pipe portal"
            );
            let prg_rom = m_crowd.bus().cartridge().image().prg_rom();
            let mut vram = [0_u8; 2048];
            vram[0x03ef] = 1; // vertical
            vram[0x0560] = 0x08; // $BC35[8] = 0x40 ($BF enabled)
            assert!(smb3::is_sideways_enterable_pipe(0x9e, &vram, prg_rom));
            assert!(smb3::is_sideways_enterable_pipe(0xb5, &vram, prg_rom));
            assert!(smb3::is_sideways_enterable_pipe(0xbf, &vram, prg_rom));
            vram[0x0560] = 0x00; // $BF disabled in group 0
            assert!(!smb3::is_sideways_enterable_pipe(0xbf, &vram, prg_rom));
            assert!(!smb3::is_smb3_enterable_pipe(0x80, &vram, prg_rom));
        }

        // Treasure Chest $52 must be exposed as active ClockExit (NOT Sun hazard!).
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x0661] = 2;
            ram[0x0671] = 0x52;
            ram[0x0076] = (580 >> 8) as u8;
            ram[0x0091] = (580 & 0xff) as u8;
            ram[0x0088] = 1;
            ram[0x00a3] = 0x80;
        }
        set_x(&mut m, 520);
        adapter
            .observe_into(&m, 4, CreatureAction::default(), &mut obs)
            .unwrap();
        assert!(
            obs.objects.iter().any(|r| {
                r[0] > 0.5
                    && r[ObjectKind::ClockExit as usize] > 0.5
                    && r[HAZARD_ENABLED_COL] < 0.5
                    && r[ACTIVE_FRAME_COL] > 0.5
            }),
            "Treasure Chest Obj $52 must emit active ClockExit"
        );
        assert!(
            !obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::Sun as usize] > 0.5),
            "Treasure Chest Obj $52 must NEVER emit Sun hazard"
        );
    }

    // 4. 8-Bowser ($18): pit-kill floor-brick damage steps, dead-boss Sun suppression,
    //    cutscene pause, and Princess Door exposure in Phase 5 ($9A=5, $0518=0).
    {
        let mut m = make_machine();
        // Fill 16 floor bricks across screen 0 rows 23..26 (cols 4..8 -> 16 bricks).
        for row in 23..27 {
            for col in 4..8 {
                write_h_tile(&mut m, col, row, 0x80);
            }
        }
        m.bus_mut().cartridge_mut().cpu_write(0x7cf6, 0x22); // full fireball HP
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x0012] = 0; // cam_x_hi = 0
            ram[0x00fd] = 0;
            ram[0x0075] = 0;
            ram[0x0090] = 64;
            ram[0x0661] = 2;
            ram[0x0671] = 0x18; // Bowser
            ram[0x0076] = 0;
            ram[0x0091] = 128;
            ram[0x0088] = 1;
            ram[0x00a3] = 0x80;
            ram[0x009a] = 1; // active fight
        }
        let mut adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3Worlds7To8, 1);
        adapter.reset_episode_tracker(&m);
        let p0 = adapter.update_after_step(&m, 1, CreatureAction::default());
        // B4: Bowser smashing just 2 floor bricks (one real slam!) must immediately award
        // partial progress and reset stall_ticks even without changing $7CF6!
        for col in 4..6 {
            write_h_tile(&mut m, col, 23, 0x00);
        }
        let p1 = adapter.update_after_step(&m, 2, CreatureAction::default());
        assert!(
            p1.crossings * 1000 + p1.crossing_milli > p0.crossings * 1000 + p0.crossing_milli,
            "B4: Bowser smashing 2 floor bricks (one slam) must award partial boss progress (p0={p0:?}, p1={p1:?})"
        );
        // Bowser falls into pit ($9A=2..4, $9A=5 with $0518>0): pauses stall & suppresses Sun hazard,
        // while keeping controls active (N1) during fall phase.
        m.bus_mut().ram_mut()[0x009a] = 3;
        m.bus_mut().ram_mut()[0x0088] = 4; // down in pit (oy >= 1024)
        m.bus_mut().ram_mut()[0x0518] = 0xd0;
        assert!(is_smb3_gameplay_active(&m));
        assert!(is_smb3_victory_stall_paused(&m));
        let p_kill = adapter.update_after_step(&m, 3, CreatureAction::default());
        assert!(
            p_kill.crossings * 1000 + p_kill.crossing_milli
                > p1.crossings * 1000 + p1.crossing_milli,
            "Bowser pit-kill ($9A >= 2) must award full 5/5 boss hits"
        );
        // Phase 5 unlock ($9A=5, $0518=0): active again, dead Bowser NOT Sun, Princess Door is ClockExit + goal!
        // Paint real Bowser arena floor at row 23 (Y=368) so door Y derives to 360 (Small Mario center).
        write_h_tile(&mut m, 0xe8 / 16, 23, 0x80);
        m.bus_mut().ram_mut()[0x009a] = 5;
        m.bus_mut().ram_mut()[0x0518] = 0;
        assert!(is_smb3_gameplay_active(&m));
        let mut obs = CreatureObservation::default();
        adapter
            .observe_into(&m, 4, CreatureAction::default(), &mut obs)
            .unwrap();
        assert!(
            !obs.objects
                .iter()
                .any(|r| r[0] > 0.5 && r[ObjectKind::Sun as usize] > 0.5),
            "dead Bowser in pit must NOT emit Sun hazard"
        );
        assert!(
            obs.objects.iter().any(|r| {
                r[0] > 0.5 && r[ObjectKind::ClockExit as usize] > 0.5 && r[ACTIVE_FRAME_COL] > 0.5
            }),
            "unlocked Princess Door must emit active ClockExit"
        );
        let sample = adapter.tick_sample(&m).expect("tick sample");
        let expected_door_y_yup = (27.0 * 16.0) - 360.0;
        assert!(
            (sample.goal.x - (0xe8 as f32 + 8.0)).abs() < 1.0
                && (sample.goal.y - expected_door_y_yup).abs() < 1.0
                && obs.self_goal[0] > 0.0,
            "N4: Princess Door must drive goal to ($E8+8, world_h-360={expected_door_y_yup}), got sample={:?}, self_goal={:?}",
            sample.goal,
            &obs.self_goal[..2]
        );
    }

    // 5. B2 & N3: Descending vertical stage (5-2: $0100 == $80, Level_7Vertical=1, wy=64) activates
    //    gameplay, earns downward progress, and live Smb3RoomDirection matches training across Y=512!
    {
        let mut m = make_machine();
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x0100] = 0x80; // B2: real ROM vertical-room IRQ mode ($80, NOT $C0!)
            ram[0x03ef] = 1; // Level_7Vertical
            ram[0x0022] = 11; // 12 vertical screens
            ram[0x0075] = 0;
            ram[0x0090] = 120;
            ram[0x0087] = 0;
            ram[0x00a2] = 64; // top of shaft -> descending!
        }
        assert!(
            is_smb3_gameplay_active(&m),
            "B2: vertical room with $0100==$80 must be active gameplay"
        );
        let mut adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3Worlds5To6, 1);
        adapter.reset_episode_tracker(&m);
        let mut live_dir = Smb3RoomDirection::default();
        let mut obs_train = CreatureObservation::default();
        let mut obs_live = CreatureObservation::default();
        adapter
            .observe_into(&m, 1, CreatureAction::default(), &mut obs_train)
            .unwrap();
        build_smb3_observation_tracked(&m, Smb3Controls::default(), &mut live_dir, &mut obs_live)
            .unwrap();
        assert!(
            obs_train.self_goal[1] < -0.1 && obs_live.self_goal[1] < -0.1,
            "descending vertical shaft must point goal downward (-Y)"
        );
        // Descend past Y = 512 (wy = 664): training AND live tracked builder must STILL agree (-Y)!
        m.bus_mut().ram_mut()[0x0087] = (664 >> 8) as u8;
        m.bus_mut().ram_mut()[0x00a2] = (664 & 0xff) as u8;
        let p = adapter.update_after_step(&m, 2, CreatureAction::default());
        assert!(
            p.crossings >= 1,
            "B2: descending 600 px with $0100==$80 must earn monotonic progress, got {p:?}"
        );
        adapter
            .observe_into(&m, 2, CreatureAction::default(), &mut obs_train)
            .unwrap();
        build_smb3_observation_tracked(&m, Smb3Controls::default(), &mut live_dir, &mut obs_live)
            .unwrap();
        assert!(
            obs_train.self_goal[1] < -0.1
                && (obs_train.self_goal[1] - obs_live.self_goal[1]).abs() < 1e-4,
            "N3: live and training vertical goal must agree past Y=512 (train={}, live={})",
            obs_train.self_goal[1],
            obs_live.self_goal[1]
        );
    }

    // 6. B3: Round-trip bonus room detour cannot inflate score even immediately upon return OR if
    //    stalling inside the bonus room, while 4-6 multi-door progression still earns new ground!
    {
        let mut m = make_machine();
        let mut adapter = Smb3Adapter::new(NesSmb3CoursePattern::Smb3_1_1, 1);
        adapter.reset_episode_tracker(&m);
        // Walk A: 40 -> 2000 (delta 1960), then enter mid-stage bonus room B and walk 40 -> 700.
        set_x(&mut m, 2000);
        let p_before_pipe = adapter.update_after_step(&m, 1, CreatureAction::default());
        m.bus_mut().ram_mut()[0x0061] = 0x93;
        m.bus_mut().ram_mut()[0x0062] = 0xbc;
        set_x(&mut m, 40);
        let _ = adapter.update_after_step(&m, 2, CreatureAction::default());
        set_x(&mut m, 700);
        let p_in_bonus = adapter.update_after_step(&m, 3, CreatureAction::default());
        // Compare against reaching Goal Card clamp (x=2672 -> delta 2632) cleanly without bonus.
        let mut m_clean = make_machine();
        let mut a_clean = Smb3Adapter::new(NesSmb3CoursePattern::Smb3_1_1, 1);
        a_clean.reset_episode_tracker(&m_clean);
        set_x(&mut m_clean, 2672);
        let p_clean = a_clean.update_after_step(&m_clean, 1, CreatureAction::default());
        assert!(
            p_in_bonus.crossings * 1000 + p_in_bonus.crossing_milli
                < p_clean.crossings * 1000 + p_clean.crossing_milli,
            "B3: stalling inside mid-stage bonus room must never outscore reaching Goal Card ({p_in_bonus:?} vs {p_clean:?})"
        );
        // Return to A at the SAME x=2000 -> provisional bonus credit rolls back immediately!
        m.bus_mut().ram_mut()[0x0061] = 0x10;
        m.bus_mut().ram_mut()[0x0062] = 0xa0;
        set_x(&mut m, 2000);
        let p_returned = adapter.update_after_step(&m, 4, CreatureAction::default());
        assert_eq!(
            (p_returned.crossings, p_returned.crossing_milli),
            (p_before_pipe.crossings, p_before_pipe.crossing_milli),
            "B3: returning from bonus room must immediately roll back provisional bonus credit"
        );
        // Walk forward in A to x=2672 -> EXACT equality with direct route!
        set_x(&mut m, 2672);
        let p_detour = adapter.update_after_step(&m, 5, CreatureAction::default());
        assert_eq!(
            (
                p_detour.crossings,
                p_detour.crossing_milli,
                p_detour.cleared
            ),
            (p_clean.crossings, p_clean.crossing_milli, p_clean.cleared),
            "B3: closed bonus room detour must match direct route exactly at Goal Card clamp"
        );
        // Re-entering B at x=40..700 must earn 0 new progress!
        m.bus_mut().ram_mut()[0x0061] = 0x93;
        m.bus_mut().ram_mut()[0x0062] = 0xbc;
        set_x(&mut m, 40);
        let _ = adapter.update_after_step(&m, 6, CreatureAction::default());
        set_x(&mut m, 700);
        let p_reenter = adapter.update_after_step(&m, 7, CreatureAction::default());
        assert_eq!(
            (p_reenter.crossings, p_reenter.crossing_milli),
            (p_clean.crossings, p_clean.crossing_milli),
            "re-entering closed bonus room must earn 0 extra progress"
        );
        // Advancing in a 4-6 sibling room past prior max_pos when a goal appears still counts!
        {
            let ram = m.bus_mut().ram_mut();
            ram[0x0661] = 2;
            ram[0x0671] = 0x41; // goal visible in sibling room lifts provisional cap
            ram[0x0076] = (1400 >> 8) as u8;
            ram[0x0091] = (1400 & 0xff) as u8;
        }
        set_x(&mut m, 1280);
        let p_sibling = adapter.update_after_step(&m, 8, CreatureAction::default());
        assert!(
            p_sibling.crossings > p_clean.crossings,
            "genuinely advancing past prior max_pos in a 4-6 sibling room must still earn progress"
        );
    }
    let _ = smb3::is_smb3_enterable_door;
}

#[test]
#[ignore = "requires external user-supplied US NTSC Super Mario Bros. 3 ROM"]
fn real_rom_smb3_endings_cutscenes_and_portals() {
    use super::{
        NesGameAdapter,
        smb3::{self, SMB3_STAGES, Smb3Adapter, is_smb3_gameplay_active},
    };
    use crate::creature_task::CreatureAction;
    use engine_common::{ClockDuckOutcome, NesSmb3CoursePattern};
    use engine_nes::{
        AudioOutput, ControllerButtons, FrameInput, MachineConfig, NesMachine, VideoOutput,
    };
    use engine_rapier::world::polar::policy::{CreatureObservation, ObjectKind};

    const HAZARD_ENABLED_COL: usize = 1 + ObjectKind::ClockExit as usize + 9;
    const ACTIVE_FRAME_COL: usize = HAZARD_ENABLED_COL + 1;

    let image = smb3::resolve_rom().expect("local US NTSC SMB3 ROM");
    let make_stage = |stage_idx: usize, pattern: NesSmb3CoursePattern| {
        let mut m = NesMachine::power_on(
            (*image).clone(),
            MachineConfig {
                video: VideoOutput::Disabled,
                audio: AudioOutput::Disabled,
                ..MachineConfig::default()
            },
        );
        let mut a = Smb3Adapter::new(pattern, 1);
        a.set_test_route(vec![stage_idx]);
        a.boot_to_gameplay(&mut m, 1, 0)
            .unwrap_or_else(|e| panic!("boot stage {} failed: {e}", SMB3_STAGES[stage_idx].label));
        a.reset_episode_tracker(&m);
        (m, a)
    };

    // 1. Real 1-1: scroll cleanly into the dark Goal Card room so SMB3 natively spawns Obj $41,
    //    then verify (1a) holding RIGHT under $41 earns 0 extra progress past ox-16 and stalls,
    //    and (1b) scripted_controls jumps under $41 and naturally clears 1-1!
    let scroll_1_1_to_goal_room = |m: &mut NesMachine, seq: &mut u64| -> u16 {
        let end_x = u16::from(m.bus().ram()[0x0022]) * 256;
        assert!(
            end_x >= 2048,
            "1-1 Horz_Scroll_Max expected >= 2048, got {end_x}"
        );
        for _ in 0..400 {
            let cam_x = {
                let ram = m.bus().ram();
                (u16::from(ram[0x0012]) << 8) | u16::from(ram[0x00fd])
            };
            if cam_x >= end_x {
                break;
            }
            {
                let ram = m.bus_mut().ram_mut();
                let next_x = (cam_x + 144).min(end_x + 32);
                ram[0x0075] = (next_x >> 8) as u8;
                ram[0x0090] = next_x as u8;
                ram[0x0087] = 1;
                ram[0x00a2] = 0x70;
                ram[0x00bd] = 0x20;
                ram[0x00cf] = 0;
                ram[0x0552] = 20; // hurt invuln while scrolling to end room
            }
            m.run_frame_with_input(FrameInput::new(
                *seq,
                [ControllerButtons::RIGHT, ControllerButtons::NONE],
            ))
            .unwrap();
            *seq += 1;
        }
        // Settle Mario grounded at the left side of the dark goal room (end_x + 32).
        {
            let ram = m.bus_mut().ram_mut();
            let px = end_x + 32;
            ram[0x0075] = (px >> 8) as u8;
            ram[0x0090] = px as u8;
            ram[0x0087] = 1;
            ram[0x00a2] = 0x80;
            ram[0x00bd] = 0;
            ram[0x00cf] = 0;
        }
        for _ in 0..12 {
            m.run_frame_with_input(FrameInput::new(
                *seq,
                [ControllerButtons::NONE, ControllerButtons::NONE],
            ))
            .unwrap();
            *seq += 1;
        }
        end_x
    };

    // 1a. Holding RIGHT only (running straight under Obj $41 into the right wall) must clamp
    //     progress at ox - 16 and stall out instead of earning an extra `gaps` milestone.
    {
        let (mut m, mut a) = make_stage(0, NesSmb3CoursePattern::Smb3_1_1);
        let mut seq = m.last_applied_input().sequence_id + 1;
        let _end_x = scroll_1_1_to_goal_room(&mut m, &mut seq);
        a.reset_episode_tracker(&m);
        let card_x = (0..8)
            .find_map(|s| {
                let ram = m.bus().ram();
                if ram[0x0661 + s] == 2 && ram[0x0671 + s] == 0x41 {
                    Some((i32::from(ram[0x0076 + s]) << 8) | i32::from(ram[0x0091 + s]))
                } else {
                    None
                }
            })
            .expect("real 1-1 must natively spawn Obj $41 on final screen");
        let mut peak_at_clamp = None;
        let mut reached_wall_past_card = false;
        let mut timed_out = false;
        for tick in 1..=600_u64 {
            m.run_frame_with_input(FrameInput::new(
                seq,
                [
                    ControllerButtons::RIGHT | ControllerButtons::B,
                    ControllerButtons::NONE,
                ],
            ))
            .unwrap();
            seq += 1;
            let p = a.update_after_step(&m, tick, a.default_action());
            let wx = {
                let ram = m.bus().ram();
                (i32::from(ram[0x0075]) << 8) | i32::from(ram[0x0090])
            };
            if wx >= card_x - 16 && peak_at_clamp.is_none() {
                peak_at_clamp = Some((p.crossings, p.crossing_milli, p.cleared));
            }
            if let Some(peak) = peak_at_clamp {
                assert_eq!(
                    (p.crossings, p.crossing_milli, p.cleared),
                    peak,
                    "running past real 1-1 Obj $41 (wx={wx}, card_x={card_x}) must earn 0 extra progress"
                );
            }
            if wx > card_x + 48 {
                reached_wall_past_card = true;
            }
            if p.outcome == Some(ClockDuckOutcome::TimedOut) {
                timed_out = true;
                break;
            }
        }
        assert!(
            reached_wall_past_card,
            "holding RIGHT must run Mario under Obj $41 to the right wall"
        );
        assert!(
            timed_out,
            "running under Obj $41 into the right wall must stall out as TimedOut"
        );
    }

    // 1b. scripted_controls jumps under real 1-1 Obj $41, observes active ClockExit + goal parity,
    //     and clears the stage naturally (`ClockDuckOutcome::Exited`).
    {
        let (mut m, mut a) = make_stage(0, NesSmb3CoursePattern::Smb3_1_1);
        let mut seq = m.last_applied_input().sequence_id + 1;
        let end_x = scroll_1_1_to_goal_room(&mut m, &mut seq);
        a.reset_episode_tracker(&m);
        let mut saw_card = false;
        let mut cleared_1_1 = false;
        let mut obs = CreatureObservation::default();
        for tick in 1..=700_u64 {
            let act = if is_smb3_gameplay_active(&m) {
                a.scripted_controls(&m)
            } else {
                a.default_action()
            };
            let btn = a.controls_to_buttons(act);
            m.run_frame_with_input(FrameInput::new(seq, [btn, ControllerButtons::NONE]))
                .unwrap();
            seq += 1;
            if is_smb3_gameplay_active(&m) {
                let ram = m.bus().ram();
                if (0..8).any(|s| ram[0x0661 + s] == 2 && ram[0x0671 + s] == 0x41) {
                    saw_card = true;
                    a.observe_into(&m, tick, act, &mut obs).unwrap();
                    let sample = a.tick_sample(&m).expect("sample");
                    assert!(
                        obs.objects.iter().any(|r| {
                            r[0] > 0.5
                                && r[ObjectKind::ClockExit as usize] > 0.5
                                && r[ACTIVE_FRAME_COL] > 0.5
                        }),
                        "real 1-1 Obj $41 must emit active ClockExit"
                    );
                    assert!(
                        (sample.goal.x - (f32::from(end_x) + 128.0 + 8.0)).abs() <= 24.0,
                        "real 1-1 tick_sample().goal must point to Obj $41, got {:?}",
                        sample.goal
                    );
                }
            }
            let p = a.update_after_step(&m, tick, act);
            if p.outcome == Some(ClockDuckOutcome::Exited) {
                cleared_1_1 = true;
                break;
            }
            assert_ne!(
                p.outcome,
                Some(ClockDuckOutcome::TimedOut),
                "real 1-1 scripted clear must not time out during Goal Card celebration \
                 (tick={tick}, saw_card={saw_card}, active={}, wx={}, wy={}, exit={}, card={:?})",
                is_smb3_gameplay_active(&m),
                (i32::from(m.bus().ram()[0x0075]) << 8) | i32::from(m.bus().ram()[0x0090]),
                (i32::from(m.bus().ram()[0x0087] as i8) << 8) | i32::from(m.bus().ram()[0x00a2]),
                m.bus().ram()[0x0014],
                (0..8)
                    .filter(|&s| m.bus().ram()[0x0661 + s] == 2 && m.bus().ram()[0x0671 + s] == 0x41)
                    .map(|s| {
                        let r = m.bus().ram();
                        (
                            s,
                            (i32::from(r[0x0076 + s]) << 8) | i32::from(r[0x0091 + s]),
                            (i32::from(r[0x0088 + s] as i8) << 8) | i32::from(r[0x00a3 + s]),
                            r[0x00d9 + s],
                        )
                    })
                    .collect::<Vec<_>>(),
            );
        }
        assert!(
            saw_card,
            "real 1-1 must natively spawn Obj $41 on final screen"
        );
        assert!(
            cleared_1_1,
            "scripted_controls must jump under real 1-1 Obj $41 and clear the stage"
        );
    }

    // 2. Real 1-F (stage 4): verify enterable Fortress doors ($43/$42) appear in PRG-RAM and emit
    //    ClockExit portals when in view.
    {
        let (mut m, a) = make_stage(4, NesSmb3CoursePattern::Smb3World1Boss);
        let ram = m.bus().ram();
        let prg_ram = m.bus().cartridge().prg_ram();
        let mut found_door_col = None;
        for col in 0..240_i32 {
            for row in 0..27_i32 {
                let t = smb3::read_smb3_tile(ram, prg_ram, col, row);
                if smb3::is_smb3_enterable_door(t, ram) {
                    found_door_col = Some((col, row));
                    break;
                }
            }
            if found_door_col.is_some() {
                break;
            }
        }
        let (dcol, drow) =
            found_door_col.expect("real 1-F must decode at least one enterable door");
        {
            let ram = m.bus_mut().ram_mut();
            let px = (dcol * 16).saturating_sub(32) as u16;
            let py = (drow * 16).saturating_sub(16) as u16;
            ram[0x0012] = (px.saturating_sub(64) >> 8) as u8;
            ram[0x00fd] = px.saturating_sub(64) as u8;
            ram[0x0075] = (px >> 8) as u8;
            ram[0x0090] = px as u8;
            ram[0x0087] = (py >> 8) as u8;
            ram[0x00a2] = py as u8;
        }
        let mut obs = CreatureObservation::default();
        a.observe_into(&m, 1, CreatureAction::default(), &mut obs)
            .unwrap();
        assert!(
            obs.objects.iter().any(|r| {
                r[0] > 0.5
                    && r[ObjectKind::ClockExit as usize] > 0.5
                    && r[HAZARD_ENABLED_COL] < 0.5
                    && r[ACTIVE_FRAME_COL] < 0.5
            }),
            "real 1-F enterable door at ({dcol},{drow}) must emit ClockExit portal"
        );
    }

    // 3. B1: Real Airships (all 8 Worlds!) must stay active & controllable past frame 3
    //    (despite $0566==5 incrementing $7CF1), must NEVER false-clear at max_ticks(), and
    //    1-Airship final screen must contain an enterable pipe.
    {
        for (idx, stage) in SMB3_STAGES.iter().enumerate() {
            if !stage.label.ends_with("Airship") {
                continue;
            }
            let (mut m, mut a) = make_stage(idx, NesSmb3CoursePattern::Smb3World1Boss);
            let seq0 = m.last_applied_input().sequence_id + 1;
            let mut active_frames = 0_u32;
            for tick in 1..=30_u64 {
                m.run_frame_with_input(FrameInput::new(
                    seq0 + tick - 1,
                    [ControllerButtons::RIGHT, ControllerButtons::NONE],
                ))
                .unwrap();
                if is_smb3_gameplay_active(&m) {
                    active_frames += 1;
                }
                let p = a.update_after_step(&m, tick, a.default_action());
                assert_eq!(
                    p.outcome, None,
                    "{} failed early at tick {tick}",
                    stage.label
                );
            }
            assert!(
                active_frames >= 25,
                "B1: {} must stay controllable past frame 3 (got only {active_frames}/30 active frames; $0566={}, $7CF1={})",
                stage.label,
                m.bus().ram()[0x0566],
                m.bus().cartridge().prg_ram()[0x1cf1]
            );
            let at_cap = a.update_after_step(&m, a.max_ticks(), a.default_action());
            assert_eq!(
                at_cap.outcome,
                Some(ClockDuckOutcome::TimedOut),
                "B1: {} must NOT false-clear at visit limit ($0566={}, $7CF1={})",
                stage.label,
                m.bus().ram()[0x0566],
                m.bus().cartridge().prg_ram()[0x1cf1]
            );
            if stage.label == "1-Airship" {
                let ram = m.bus().ram();
                let prg_ram = m.bus().cartridge().prg_ram();
                let prg_rom = m.bus().cartridge().image().prg_rom();
                let end_col = i32::from(ram[0x0022]) * 16;
                let has_end_pipe = (end_col..(end_col + 16)).any(|col| {
                    (0..27).any(|row| {
                        let t = smb3::read_smb3_tile(ram, prg_ram, col, row);
                        smb3::is_smb3_enterable_pipe(t, ram, prg_rom)
                    })
                });
                assert!(
                    has_end_pipe,
                    "real 1-Airship final screen (col {end_col}..{}) must contain an enterable pipe",
                    end_col + 16
                );
            }
        }
    }

    // 4. B2 & N2: Real 5-3 one-screen room ($0022==0) enters its pipe via scripted_controls,
    //    and real 7-1 enters its vertical room ($0100==$80) and stays active & controllable!
    if let Some(idx_5_3) = SMB3_STAGES.iter().position(|s| s.label == "5-3") {
        let (mut m, mut a) = make_stage(idx_5_3, NesSmb3CoursePattern::Smb3Worlds5To6);
        assert_eq!(
            m.bus().ram()[0x0022],
            0,
            "5-3 opening room has Horz_Scroll_Max == 0"
        );
        let start_lay = (m.bus().ram()[0x0061], m.bus().ram()[0x0062]);
        let seq0 = m.last_applied_input().sequence_id + 1;
        let mut entered_sub = false;
        for tick in 1..=400_u64 {
            let act = if is_smb3_gameplay_active(&m) {
                a.scripted_controls(&m)
            } else {
                a.default_action()
            };
            let btn = a.controls_to_buttons(act);
            m.run_frame_with_input(FrameInput::new(
                seq0 + tick - 1,
                [btn, ControllerButtons::NONE],
            ))
            .unwrap();
            let _ = a.update_after_step(&m, tick, act);
            if (m.bus().ram()[0x0061], m.bus().ram()[0x0062]) != start_lay
                && is_smb3_gameplay_active(&m)
            {
                entered_sub = true;
                break;
            }
        }
        assert!(
            entered_sub,
            "N2: scripted_controls must enter real 5-3 one-screen room pipe ($0022 == 0); \
             wx={}, wy={}, col={}, feet_row={}, tile_feet=0x{:02x}, goal={:?}, lay={:02x}{:02x} vs {:02x}{:02x}, active={}",
            (i32::from(m.bus().ram()[0x0075]) << 8) | i32::from(m.bus().ram()[0x0090]),
            (i32::from(m.bus().ram()[0x0087] as i8) << 8) | i32::from(m.bus().ram()[0x00a2]),
            (((i32::from(m.bus().ram()[0x0075]) << 8) | i32::from(m.bus().ram()[0x0090])) + 8)
                .div_euclid(16),
            (((i32::from(m.bus().ram()[0x0087] as i8) << 8) | i32::from(m.bus().ram()[0x00a2]))
                + 32)
                .div_euclid(16),
            smb3::read_smb3_tile(
                m.bus().ram(),
                m.bus().cartridge().prg_ram(),
                (((i32::from(m.bus().ram()[0x0075]) << 8) | i32::from(m.bus().ram()[0x0090])) + 8)
                    .div_euclid(16),
                (((i32::from(m.bus().ram()[0x0087] as i8) << 8)
                    | i32::from(m.bus().ram()[0x00a2]))
                    + 32)
                    .div_euclid(16),
            ),
            a.tick_sample(&m).map(|s| s.goal),
            m.bus().ram()[0x0062],
            m.bus().ram()[0x0061],
            start_lay.1,
            start_lay.0,
            is_smb3_gameplay_active(&m),
        );
    }

    if let Some(idx_7_1) = SMB3_STAGES.iter().position(|s| s.label == "7-1") {
        let (mut m, mut a) = make_stage(idx_7_1, NesSmb3CoursePattern::Smb3Worlds7To8);
        let seq0 = m.last_applied_input().sequence_id + 1;
        let mut saw_vertical_active = false;
        for tick in 1..=350_u64 {
            let act = if is_smb3_gameplay_active(&m) {
                a.scripted_controls(&m)
            } else {
                a.default_action()
            };
            let btn = a.controls_to_buttons(act);
            m.run_frame_with_input(FrameInput::new(
                seq0 + tick - 1,
                [btn, ControllerButtons::NONE],
            ))
            .unwrap();
            let _ = a.update_after_step(&m, tick, act);
            if m.bus().ram()[0x03ef] != 0 && is_smb3_gameplay_active(&m) {
                saw_vertical_active = true;
                break;
            }
        }
        assert!(
            saw_vertical_active,
            "B2: real 7-1 vertical room ($0100==$80) must be active & controllable after entering door"
        );
    }

    // 5. Real 7-Piranha1: check SMB3_STAGES contains it and Obj $52 Chest is ClockExit.
    if let Some(p_idx) = SMB3_STAGES.iter().position(|s| s.label == "7-Piranha1") {
        let (mut m, a) = make_stage(p_idx, NesSmb3CoursePattern::Smb3Worlds7To8);
        {
            let ram = m.bus_mut().ram_mut();
            let px = (u16::from(ram[0x0075]) << 8) | u16::from(ram[0x0090]);
            let cx = px.saturating_add(48);
            ram[0x0661] = 2;
            ram[0x0671] = 0x52; // Treasure Chest
            ram[0x0076] = (cx >> 8) as u8;
            ram[0x0091] = cx as u8;
            ram[0x0088] = ram[0x0087];
            ram[0x00a3] = ram[0x00a2];
        }
        let mut obs = CreatureObservation::default();
        a.observe_into(&m, 1, CreatureAction::default(), &mut obs)
            .unwrap();
        assert!(
            obs.objects.iter().any(|r| {
                r[0] > 0.5
                    && r[ObjectKind::ClockExit as usize] > 0.5
                    && r[HAZARD_ENABLED_COL] < 0.5
                    && r[ACTIVE_FRAME_COL] > 0.5
            }),
            "real 7-Piranha1 Treasure Chest Obj $52 must emit active ClockExit (not Sun)"
        );
    }
}
