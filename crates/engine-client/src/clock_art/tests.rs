use super::*;
use engine_common::RenderColor;
use std::fs;

fn indexed_duck(alpha: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 13, 8);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_palette(vec![0, 0, 0, 12, 34, 56]);
    encoder.set_trns(vec![0, alpha]);
    let mut writer = encoder.write_header().unwrap();
    let pixels: Vec<_> = Sprite::Duck
        .original()
        .pixels()
        .iter()
        .map(|p| u8::from(p.is_some()))
        .collect();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    bytes
}

#[test]
fn exported_poses_round_trip_without_changing_colors_or_geometry() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("Clock art");
    export(&folder).unwrap();
    assert_eq!(fs::read_dir(&folder).unwrap().count(), Sprite::ALL.len());
    for sprite in Sprite::ALL {
        let mut drawing = Drawing::new(sprite);
        assert!(drawing.refresh(&folder));
        assert_eq!(drawing.error, None);
        assert_eq!(drawing.original, drawing.draft);
        assert!(!drawing.refresh(&folder));
        for left in [false, true] {
            let pose = Pose {
                left,
                accessory: true,
                lean: 0.75,
                ..Pose::default()
            };
            assert_eq!(drawing.original.preview(pose), drawing.draft.preview(pose));
        }
    }
}

#[test]
fn a_partial_save_or_wrong_pose_keeps_the_last_good_edit_and_recovers() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path();
    let path = folder.join("duck.png");
    let edit = indexed_duck(255);
    fs::write(&path, &edit).unwrap();
    // Opening the studio twice only fills in missing files.
    export(folder).unwrap();
    export(folder).unwrap();
    assert_eq!(fs::read(&path).unwrap(), edit);
    let mut drawing = Drawing::new(Sprite::Duck);
    assert!(drawing.refresh(folder));
    assert_eq!(drawing.error, None);
    let (colors, shape) = drawing.changes();
    assert_eq!(shape, 0);
    assert!(colors > 0);
    let pose = Pose::default();
    let edited = drawing.draft.preview(pose);
    assert_ne!(edited, drawing.original.preview(pose));
    for bad in [
        edit[..edit.len() / 2].to_vec(),
        fs::read(folder.join("crow.png")).unwrap(),
        indexed_duck(128),
    ] {
        fs::write(&path, bad).unwrap();
        assert!(drawing.refresh(folder));
        assert!(drawing.error.is_some());
        assert_eq!(drawing.draft.preview(pose), edited);
        assert!(!drawing.refresh(folder));
        assert!(drawing.error.is_some());
    }
    fs::remove_file(&path).unwrap();
    assert!(drawing.refresh(folder));
    assert!(drawing.error.is_some());
    assert_eq!(drawing.draft.preview(pose), edited);
    fs::write(&path, edit).unwrap();
    assert!(drawing.refresh(folder));
    assert_eq!(drawing.error, None);
    assert_eq!(drawing.draft.preview(pose), edited);
}

#[test]
fn drawing_outside_the_original_mask_is_visible_and_flagged() {
    for sprite in Sprite::ALL {
        let mut drawing = Drawing::new(sprite);
        let clear = drawing
            .draft
            .pixels_mut()
            .iter_mut()
            .find(|p| p.is_none())
            .unwrap();
        *clear = Some(RenderColor::RED);
        assert_eq!(drawing.changes(), (0, 1));
        for left in [false, true] {
            let pose = Pose {
                left,
                ..Pose::default()
            };
            assert_ne!(drawing.original.preview(pose), drawing.draft.preview(pose));
        }
    }
}

#[test]
fn animated_pecks_begin_with_the_selected_png() {
    for selected in [2, 4] {
        let options = ArtOptions {
            selected,
            playing: true,
            ..Default::default()
        };
        assert_eq!(options.sample(0).0, selected as usize);
        assert_eq!(options.sample(10).0, selected as usize - 1);
        assert_eq!(options.sample(20).0, selected as usize);
    }
}

#[test]
fn playable_duck_uses_new_art_only_for_the_requested_frame() {
    use engine_common::Scenario;
    use scenario_clock::{
        ClockAction, ClockConfig, ClockReading, ClockScenario, creature_art::Pack,
    };
    use std::time::Duration;
    let mut state = ClockScenario::init(ClockConfig::default(), 42);
    ClockScenario::step(
        &mut state,
        &[
            ClockAction::set_reading(ClockReading::new(12, 34, 0).unwrap()),
            ClockAction::toggle_player_duck(1),
        ],
        Duration::ZERO,
    );
    for _ in 0..120 {
        ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
    }
    let render = || ClockScenario::render_frame(&state);
    let original = render();
    let mut pack = Pack::new(Sprite::ALL.map(Sprite::original).into());
    assert_eq!(pack.draw_frame(render), original);
    for pixel in pack.drawings[0].pixels_mut().iter_mut().flatten() {
        *pixel = RenderColor::rgb(0.0, 1.0, 0.25);
    }
    assert_ne!(pack.draw_frame(render), original);
    assert_eq!(render(), original);
}

#[test]
fn the_new_templates_animate_and_mirror_without_touching_the_png() {
    for sprite in [
        Sprite::NeonTetra,
        Sprite::ZebraDanio,
        Sprite::Corydoras,
        Sprite::Spider,
        Sprite::Spaceling,
        Sprite::Sheep,
    ] {
        let drawing = sprite.original();
        let options = ArtOptions {
            selected: sprite as i32,
            playing: true,
            ..Default::default()
        };
        assert_eq!(options.sprite(), sprite);
        let still = drawing.preview(options.sample(0).1);
        let moving = options.sample(4).1;
        assert_ne!(still, drawing.preview(moving));
        assert_ne!(
            still,
            drawing.preview(Pose {
                left: true,
                ..Pose::default()
            })
        );
        assert_ne!(
            drawing.preview(moving),
            drawing.preview(Pose {
                accessory: true,
                ..moving
            })
        );
        assert_eq!(drawing, sprite.original());
    }
}

#[test]
fn visits_apply_only_the_loaded_drawing_and_restore_the_native_frame() {
    use engine_common::Scenario;
    use scenario_clock::{
        ClockAction, ClockConfig, ClockReading, ClockScenario, creature_art::Pack,
    };
    use std::time::Duration;
    for (event, ticks, sprites) in [
        (
            ClockEventKind::Aquarium,
            20 * 60,
            &[Sprite::NeonTetra, Sprite::ZebraDanio, Sprite::Corydoras][..],
        ),
        (ClockEventKind::Spider, 120, &[Sprite::Spider][..]),
        (ClockEventKind::CountingSheep, 400, &[Sprite::Sheep][..]),
    ] {
        let mut state = ClockScenario::init(ClockConfig::default(), 42);
        ClockScenario::step(
            &mut state,
            &[
                ClockAction::set_reading(ClockReading::new(12, 34, 0).unwrap()),
                ClockAction::trigger_event(event),
            ],
            Duration::ZERO,
        );
        for _ in 0..ticks {
            ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let render = || ClockScenario::render_frame(&state);
        let original = render();
        assert_eq!(Pack::new(vec![]).draw_frame(render), original);
        for &sprite in sprites {
            // An approved PNG already draws in the original room.
            // Spotlights can tint every pixel, even a unique test color.
            let template = Pack::new(vec![sprite.original()]).draw_frame(render);
            assert_eq!(template != original, sprite.uses_template(), "{sprite:?}");
            let mut custom = sprite.original();
            for pixel in custom.pixels_mut().iter_mut().flatten() {
                *pixel = if *pixel == RenderColor::RED {
                    RenderColor::BLUE
                } else {
                    RenderColor::RED
                };
            }
            let changed = Pack::new(vec![custom]).draw_frame(render);
            assert_ne!(changed, template, "{sprite:?}");
            assert_eq!(render(), original);
        }
    }
}

#[test]
fn spaceling_png_follows_the_pilot_without_replacing_the_original() {
    use engine_common::Scenario;
    use scenario_clock::{
        ActivityOutcome, ActivityRequest, ClockAction, ClockConfig, ClockReading, ClockScenario,
        creature_art::Pack,
    };
    use std::time::Duration;
    let mut state = ClockScenario::init(ClockConfig::default(), 42);
    ClockScenario::step(
        &mut state,
        &[ClockAction::set_reading(
            ClockReading::new(12, 34, 0).unwrap(),
        )],
        Duration::ZERO,
    );
    ClockScenario::step(
        &mut state,
        &[ClockAction::activity(ActivityRequest {
            serial: 1,
            activity: ClockActivity::PreviewSpaceling,
            expected: Some(ActivityOutcome::Start),
        })],
        Duration::ZERO,
    );
    let mut suit = Sprite::Spaceling.original();
    let template = Pack::new(vec![suit.clone()]);
    for pixel in suit.pixels_mut().iter_mut().flatten() {
        *pixel = if *pixel == RenderColor::RED {
            RenderColor::BLUE
        } else {
            RenderColor::RED
        };
    }
    let mut edited = Pack::new(vec![suit]);
    for ticks in [0, 45, 180] {
        for _ in 0..ticks {
            ClockScenario::step(&mut state, &[], Duration::from_nanos(16_666_667));
        }
        let pilot = state.stranded_state().unwrap();
        assert!(pilot.spaceling.is_some());
        let render = || ClockScenario::render_frame(&state);
        let built_in = render();
        let original = template.draw_frame(render);
        assert_eq!(built_in != original, Sprite::Spaceling.uses_template());
        let room = edited.draw_frame(render);
        assert_ne!(original, room);
        assert_eq!(room.camera, built_in.camera);
        edited.follow_pilot = true;
        let mut close = edited.draw_frame(render);
        assert!(close.camera.height < room.camera.height);
        close.camera = room.camera;
        assert_eq!(
            close, room,
            "the camera must not resize the pilot or the scene"
        );
        edited.follow_pilot = false;
        assert_eq!(render(), built_in);
        assert_eq!(state.stranded_state().unwrap(), pilot);
    }
    state.set_aspect_ratio(1.0);
    edited.follow_pilot = true;
    let render = || ClockScenario::render_frame(&state);
    assert_eq!(edited.draw_frame(render).camera, render().camera);
}

#[test]
fn a_bird_folder_keeps_its_edits_and_adds_the_missing_creatures() {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path();
    let duck = indexed_duck(255);
    fs::write(folder.join("duck.png"), &duck).unwrap();
    let mut spider = Drawing::new(Sprite::Spider);
    spider.refresh(folder);
    assert!(spider.loaded().is_none());
    export(folder).unwrap();
    assert_eq!(fs::read(folder.join("duck.png")).unwrap(), duck);
    let file = folder.join("spider.png");
    let good = fs::read(&file).unwrap();
    assert!(spider.refresh(folder));
    assert_eq!(spider.loaded().as_ref(), Some(&spider.original));
    fs::write(&file, b"partial").unwrap();
    assert!(spider.refresh(folder));
    assert!(spider.error.is_some());
    assert_eq!(spider.loaded().as_ref(), Some(&spider.original));
    fs::write(file, good).unwrap();
    assert!(spider.refresh(folder));
    assert_eq!(spider.error, None);
}

#[test]
fn opening_an_existing_library_adds_the_suit_and_sheep_and_preserves_edits() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    export(path).unwrap();
    fs::remove_file(path.join("spaceling.png")).unwrap();
    fs::remove_file(path.join("sheep.png")).unwrap();
    let custom = indexed_duck(255);
    fs::write(path.join("duck.png"), &custom).unwrap();
    let originals: Vec<_> = fs::read_dir(path)
        .unwrap()
        .map(|entry| {
            let file = entry.unwrap().path();
            (file.clone(), fs::read(file).unwrap())
        })
        .collect();
    assert_eq!(originals.len(), 9);
    export(path).unwrap();
    for (file, contents) in originals {
        assert_eq!(fs::read(file).unwrap(), contents);
    }
    for sprite in [Sprite::Spaceling, Sprite::Sheep] {
        let mut drawing = Drawing::new(sprite);
        assert!(drawing.refresh(path));
        assert_eq!(drawing.loaded(), Some(drawing.original));
    }
}
