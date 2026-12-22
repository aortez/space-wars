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
    assert_eq!(drawing.changes(), (55, 0));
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
        assert!(drawing.draft.pixels()[0].is_none());
        drawing.draft.pixels_mut()[0] = Some(RenderColor::RED);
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
