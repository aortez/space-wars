//! The editable files contain only the body grids. A save can replace the
//! file, truncate it briefly or preserve its timestamp, so compare the bytes.

use engine_common::RenderColor;
use scenario_clock::creature_art::{Artwork, Sprite};
use std::fs::{self, File};
use std::io::{self, Cursor, Read};
use std::path::Path;

type Error = Box<dyn std::error::Error>;
const MAX_BYTES: usize = 1024 * 1024;

fn rgba(cell: Option<RenderColor>) -> [u8; 4] {
    let c = cell.unwrap_or(RenderColor::CLEAR);
    [c.r, c.g, c.b, c.a].map(|x| (x * 255.0).round() as u8)
}

pub fn export(folder: &Path) -> Result<(), Error> {
    fs::create_dir_all(folder)?;
    for sprite in Sprite::ALL {
        let path = folder.join(sprite.filename());
        if path.is_file() {
            continue;
        }
        let (w, h) = sprite.dimensions();
        let mut temp = tempfile::NamedTempFile::new_in(folder)?;
        let mut encoder = png::Encoder::new(&mut temp, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let bytes: Vec<_> = sprite
            .original()
            .pixels()
            .iter()
            .copied()
            .flat_map(rgba)
            .collect();
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&bytes)?;
        writer.finish()?;
        // Never replace a drawing, even if a second studio opened mid-export.
        if let Err(e) = temp.persist_noclobber(&path)
            && !(e.error.kind() == io::ErrorKind::AlreadyExists && path.is_file())
        {
            return Err(e.error.into());
        }
    }
    Ok(())
}

fn decode(sprite: Sprite, bytes: &[u8]) -> Result<Artwork, Error> {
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
    let mut draft = sprite.original();
    let mut filled = 0;
    let channels = output.color_type.samples();
    for (i, (cell, sample)) in draft
        .pixels_mut()
        .iter_mut()
        .zip(buffer[..output.buffer_size()].chunks_exact(channels))
        .enumerate()
    {
        let (r, g, b, a) = match *sample {
            [r, g, b, a] => (r, g, b, a),
            [v, a] => (v, v, v, a),
            _ => return Err("Export a PNG with transparency.".into()),
        };
        *cell = match a {
            0 => None,
            255 => {
                filled += 1;
                // Keep the original floats where the artist left the color intact.
                if rgba(*cell) == [r, g, b, a] {
                    *cell
                } else {
                    let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0);
                    Some(RenderColor::rgb(r, g, b))
                }
            }
            _ => {
                return Err(format!(
                    "Partial opacity at column {}, row {}. Use solid or clear pixels.",
                    i % w + 1,
                    i / w + 1
                )
                .into());
            }
        };
    }
    if filled == 0 || filled == w * h {
        return Err("Draw the creature on a transparent background.".into());
    }
    Ok(draft)
}

fn read(path: &Path) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err("Export a PNG of 1 MiB or less.".into());
    }
    Ok(bytes)
}

pub(super) struct Drawing {
    pub sprite: Sprite,
    pub original: Artwork,
    pub draft: Artwork,
    pub error: Option<String>,
    previous: Option<Vec<u8>>,
    loaded: bool,
}

impl Drawing {
    pub fn new(sprite: Sprite) -> Self {
        let original = sprite.original();
        Self {
            sprite,
            draft: original.clone(),
            original,
            previous: None,
            loaded: false,
            error: None,
        }
    }

    /// Bad and incomplete saves leave the last good drawing on screen.
    pub fn refresh(&mut self, folder: &Path) -> bool {
        let old_error = self.error.take();
        let result = match read(&folder.join(self.sprite.filename())) {
            Ok(bytes) if self.previous.as_ref() == Some(&bytes) => {
                self.error = old_error;
                return false;
            }
            Ok(bytes) => {
                let result = decode(self.sprite, &bytes);
                self.previous = Some(bytes);
                result
            }
            Err(e) => {
                self.previous = None;
                Err(e)
            }
        };
        match result {
            Ok(draft) => {
                self.draft = draft;
                self.loaded = true;
                true
            }
            Err(e) => {
                self.error = Some(e.to_string());
                self.error != old_error
            }
        }
    }

    /// A previously saved pack might lack a newer creature. Keep its
    /// native appearance until the first successful load.
    pub fn loaded(&self) -> Option<Artwork> {
        self.loaded.then(|| self.draft.clone())
    }

    /// Counts recolored cells and changes to the occupied cells separately.
    pub fn changes(&self) -> (usize, usize) {
        let mut colors = 0;
        let mut shape = 0;
        for (a, b) in self.original.pixels().iter().zip(self.draft.pixels()) {
            if a.is_some() != b.is_some() {
                shape += 1;
            } else if a != b {
                colors += 1;
            }
        }
        (colors, shape)
    }
}
