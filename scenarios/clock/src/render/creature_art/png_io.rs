//! PNG rules shared by the build, the maintainer tool and the live editor.
use super::Sprite;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::Path;

type Error = Box<dyn std::error::Error>;
const MAX_BYTES: usize = 1024 * 1024;

pub fn decode(sprite: Sprite, bytes: &[u8]) -> Result<Vec<[u8; 4]>, Error> {
    let mut decoder =
        png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: MAX_BYTES });
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info()?;
    let info = reader.info();
    let (w, h) = sprite.dimensions();
    if (info.width, info.height) != (w as u32, h as u32) {
        return Err(format!(
            "Got {} × {}. Export at {w} × {h} pixels.",
            info.width, info.height
        )
        .into());
    }
    if info.animation_control.is_some() {
        return Err("Export one pose as a still PNG.".into());
    }
    let mut buffer = vec![0; w * h * 4];
    let output = reader.next_frame(&mut buffer)?;
    reader.finish()?;
    let mut pixels = Vec::with_capacity(w * h);
    let mut filled = 0;
    let channels = output.color_type.samples();
    for (i, sample) in buffer[..output.buffer_size()]
        .chunks_exact(channels)
        .enumerate()
    {
        let (r, g, b, a) = match *sample {
            [r, g, b, a] => (r, g, b, a),
            [v, a] => (v, v, v, a),
            _ => return Err("Export a PNG with transparency.".into()),
        };
        pixels.push(match a {
            0 => [0; 4],
            255 => {
                filled += 1;
                [r, g, b, a]
            }
            _ => {
                return Err(format!(
                    "Partial opacity at column {}, row {}. Use solid or clear pixels.",
                    i % w + 1,
                    i / w + 1
                )
                .into());
            }
        });
    }
    if filled == 0 || filled == w * h {
        return Err("Draw the creature on a transparent background.".into());
    }
    Ok(pixels)
}

pub fn read(path: &Path) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err("Export a PNG of 1 MiB or less.".into());
    }
    Ok(bytes)
}
