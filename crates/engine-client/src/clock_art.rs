//! Live PNG comparisons for Clock's pixel birds.

mod files;
#[cfg(test)]
mod tests;
pub use files::export;

use super::ClockArtWindow;
use crate::raster::{RasterOptions, RasterRenderer};
use crate::render::{FrameLayout, Viewport};
use files::Drawing;
use scenario_clock::bird_art::{Artwork, Pose, Sprite};
use slint::{ComponentHandle, Image, Timer, TimerMode};
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Controls {
    selected: usize,
    playing: bool,
    left: bool,
    accessory: bool,
    light: bool,
}

impl Controls {
    fn read(window: &ClockArtWindow) -> Self {
        Self {
            selected: window.get_selected() as usize,
            playing: window.get_playing(),
            left: window.get_mirrored(),
            accessory: window.get_accessory(),
            light: window.get_light(),
        }
    }

    // Both panes sample the same pose. A peck alternates the two drawings.
    fn sample(self, tick: usize) -> (usize, Pose) {
        let mut pose = Pose {
            left: self.left,
            accessory: self.accessory,
            light_background: self.light,
            ..Pose::default()
        };
        let mut index = self.selected;
        if self.playing {
            let phase = tick % 40;
            let pulse = libm::sinf((tick % 12) as f32 * std::f32::consts::TAU / 12.0);
            match Sprite::ALL[index] {
                Sprite::Duck if phase < 16 => pose.stride = ((phase / 2) % 2) as f32,
                Sprite::Duck if phase < 32 => pose.lean = 1.0 - (phase as f32 - 24.0).abs() / 8.0,
                Sprite::Duck => pose.tucked = true,
                Sprite::Crow | Sprite::Magpie => pose.wing = Some(pulse),
                Sprite::CrowPeck | Sprite::MagpiePeck if phase % 20 < 10 => index -= 1,
                _ => {}
            }
        }
        (index, pose)
    }
}

fn image(renderer: &mut RasterRenderer, drawing: &Artwork, pose: Pose) -> Image {
    renderer.image_from_frames_with_layout(
        &[drawing.preview(pose)],
        Viewport::new(432.0, 288.0),
        FrameLayout::EqualHorizontal,
        RasterOptions::default(),
    )
}

fn show_status(window: &ClockArtWindow, drawing: &Drawing) {
    let name = drawing.sprite.filename();
    let (w, h) = drawing.sprite.dimensions();
    window.set_filename(format!("{name}   ·   {w} × {h} pixels").into());
    let (colors, shape) = drawing.changes();
    window.set_warning(drawing.error.is_some() || shape > 0);
    let status = if let Some(error) = &drawing.error {
        format!("Preview unchanged. {error}")
    } else if shape > 0 {
        format!(
            "{shape} silhouette {} changed. Check spacing and accessories.",
            if shape == 1 { "pixel" } else { "pixels" }
        )
    } else if colors > 0 {
        format!(
            "Updated from disk. {colors} {} recolored. The silhouette matches the original.",
            if colors == 1 { "pixel" } else { "pixels" }
        )
    } else {
        "Matches the original. Edit this PNG in your art app and save to update the preview.".into()
    };
    window.set_status(status.into());
}

fn open_folder(path: &Path) -> std::io::Result<()> {
    let program = if cfg!(target_os = "windows") {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(program).arg(path).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn run(folder: &Path) -> Result<(), Box<dyn std::error::Error>> {
    export(folder)?;
    let folder = std::path::absolute(folder)?;
    let window = ClockArtWindow::new()?;
    window.set_folder(folder.to_string_lossy().as_ref().into());
    let location = folder.clone();
    let weak = window.as_weak();
    window.on_open_folder(move || {
        if let Err(e) = open_folder(&location)
            && let Some(window) = weak.upgrade()
        {
            window.set_warning(true);
            window.set_status(format!("Could not open the folder. {e}").into());
        }
    });
    let mut drawings = Sprite::ALL.map(Drawing::new);
    let mut renderer = RasterRenderer::new();
    let weak = window.as_weak();
    let mut previous = None;
    let mut last_check = None;
    let mut tick = 0;
    let mut update = move || {
        let Some(window) = weak.upgrade() else { return };
        let controls = Controls::read(&window);
        let mut dirty = previous != Some(controls);
        if dirty {
            tick = 0;
            previous = Some(controls);
        }
        if dirty || last_check.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(400)) {
            last_check = Some(Instant::now());
            for drawing in &mut drawings {
                dirty |= drawing.refresh(&folder);
            }
        }
        if !dirty && !controls.playing {
            return;
        }
        let (index, pose) = controls.sample(tick);
        tick = (tick + 1) % 120;
        if dirty {
            show_status(&window, &drawings[controls.selected]);
        }
        let drawing = &drawings[index];
        window.set_original(image(&mut renderer, &drawing.original, pose));
        window.set_draft(image(&mut renderer, &drawing.draft, pose));
    };
    update();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(60), update);
    window.run()?;
    Ok(())
}
