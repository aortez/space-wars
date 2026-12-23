//! The editable files contain only the body grids. A save can replace the
//! file, truncate it briefly or preserve its timestamp, so compare the bytes.

use scenario_clock::creature_art::{Artwork, Sprite, png_io};
use std::fs;
use std::io;
use std::path::Path;

type Error = Box<dyn std::error::Error>;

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
        let bytes: Vec<_> = sprite.original().rgba().flatten().collect();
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
        let result = match png_io::read(&folder.join(self.sprite.filename())) {
            Ok(bytes) if self.previous.as_ref() == Some(&bytes) => {
                self.error = old_error;
                return false;
            }
            Ok(bytes) => {
                let result = Artwork::decode(self.sprite, &bytes);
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
