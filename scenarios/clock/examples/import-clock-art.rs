//! Check one drawing returned by an artist. Only --apply updates the default.
use clap::Parser;
use scenario_clock::creature_art::Sprite;
use std::path::{Path, PathBuf};

#[path = "../src/render/creature_art/png_io.rs"]
mod png_io;

type Error = Box<dyn std::error::Error>;

#[derive(Parser)]
struct Args {
    /// One returned drawing, named as in the Clock Art folder.
    png: PathBuf,
    /// Write just this drawing into Clock's built-in artwork.
    #[arg(long)]
    apply: bool,
}

fn main() -> Result<(), Error> {
    let args = Args::parse();
    let art = Path::new(env!("CARGO_MANIFEST_DIR")).join("art");
    import(&args.png, &art, args.apply)
}

fn import(input: &Path, art: &Path, apply: bool) -> Result<(), Error> {
    let sprite = Sprite::ALL
        .into_iter()
        .find(|s| input.file_name().is_some_and(|f| f == s.filename()))
        .ok_or_else(|| {
            format!(
                "Unknown drawing. Expected one of {}",
                Sprite::ALL.map(Sprite::filename).join(", ")
            )
        })?;
    let pixels = png_io::decode(sprite, &png_io::read(input)?)?;
    let mut recolored = 0;
    let mut outline = 0;
    for (original, &pixel) in sprite.original().rgba().zip(&pixels) {
        if original[3] != pixel[3] {
            outline += 1;
        } else if original != pixel {
            recolored += 1;
        }
    }
    let (w, h) = sprite.dimensions();
    let name = sprite.filename();
    println!("{name} ({w} × {h})  {recolored} recolored, {outline} outline changes");
    if outline > 0 {
        println!("Check the outline against moving parts in Art Studio.");
    }
    if !apply {
        println!("Checked only. Pass --apply to make this the default.");
        return Ok(());
    }
    // Re-encode to leave editor metadata and transparent RGB data behind.
    let target = art.join(name);
    let mut temp = tempfile::NamedTempFile::new_in(art)?;
    let mut encoder = png::Encoder::new(&mut temp, w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels.as_flattened())?;
    writer.finish()?;
    temp.persist(&target)?;
    println!(
        "Wrote {}. Rebuild Clock and review the change in Git.",
        target.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn palette(sprite: Sprite, alpha: u8) -> Vec<u8> {
        let (w, h) = sprite.dimensions();
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, w as u32, h as u32);
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_palette(vec![128, 240, 40, 201, 75, 30]);
        encoder.set_trns(vec![0, alpha]);
        encoder
            .add_text_chunk("Comment".into(), "Editor metadata".into())
            .unwrap();
        let mut writer = encoder.write_header().unwrap();
        let mut pixels = vec![0; w * h];
        pixels[3] = 1;
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
        bytes
    }

    #[test]
    fn sixteen_bit_opacity_is_checked_before_converting_to_eight_bits() {
        let sprite = Sprite::Spaceling;
        let (w, h) = sprite.dimensions();
        for alpha in [0u16, 1, 65534, 65535] {
            let mut bytes = Vec::new();
            let mut encoder = png::Encoder::new(&mut bytes, w as u32, h as u32);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Sixteen);
            let mut writer = encoder.write_header().unwrap();
            let mut pixels = vec![0; w * h * 8];
            pixels[..8].copy_from_slice(&[10, 10, 20, 20, 30, 30, 255, 255]);
            pixels[14..16].copy_from_slice(&alpha.to_be_bytes());
            writer.write_image_data(&pixels).unwrap();
            writer.finish().unwrap();
            let result = png_io::decode(sprite, &bytes);
            if alpha == 0 || alpha == u16::MAX {
                let decoded = result.unwrap();
                assert_eq!(decoded[0], [10, 20, 30, 255]);
                assert_eq!(decoded[1][3], alpha as u8);
            } else {
                let error = result.unwrap_err().to_string();
                assert!(
                    error.contains("Partial opacity at column 2, row 1"),
                    "{error}"
                );
            }
        }
    }

    #[test]
    fn checks_only_then_promotes_one_drawing_without_editor_data() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let input = source.path().join("spaceling.png");
        let accepted = target.path().join("spaceling.png");
        let other = target.path().join("duck.png");
        let bytes = palette(Sprite::Spaceling, 255);
        fs::write(&input, &bytes).unwrap();
        fs::write(&other, b"already approved").unwrap();
        import(&input, target.path(), false).unwrap();
        assert!(!accepted.exists());
        import(&input, target.path(), true).unwrap();
        let clean = fs::read(&accepted).unwrap();
        assert!(!clean.windows(4).any(|b| b == b"tEXt"));
        let pixels = png_io::decode(Sprite::Spaceling, &clean).unwrap();
        assert_eq!(pixels[0], [0; 4]);
        assert_eq!(pixels[3], [201, 75, 30, 255]);
        import(&input, target.path(), true).unwrap();
        assert_eq!(fs::read(&accepted).unwrap(), clean);
        assert_eq!(fs::read(&other).unwrap(), b"already approved");
        assert_eq!(fs::read(&input).unwrap(), bytes);
    }

    #[test]
    fn bad_returns_leave_approved_art_untouched() {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let input = source.path().join("duck.png");
        let accepted = target.path().join("duck.png");
        let saved = palette(Sprite::Duck, 255);
        fs::write(&accepted, &saved).unwrap();
        for invalid in [
            palette(Sprite::Crow, 255),
            palette(Sprite::Duck, 100),
            vec![0; 1_048_577],
            saved[..saved.len() / 2].to_vec(),
        ] {
            fs::write(&input, invalid).unwrap();
            assert!(import(&input, target.path(), true).is_err());
            assert_eq!(fs::read(&accepted).unwrap(), saved);
        }
        let unknown = source.path().join("goose.png");
        fs::write(&unknown, saved).unwrap();
        assert!(import(&unknown, target.path(), true).is_err());
        assert_eq!(fs::read_dir(target.path()).unwrap().count(), 1);
    }
}
