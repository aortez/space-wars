//! Live PNG comparisons for Clock's creatures.

mod files;
mod library;
#[cfg(unix)]
pub(crate) use library::inventory;
pub(crate) use library::{activate, handle_action};
#[cfg(test)]
mod tests;
pub use files::export;

use crate::launcher::{Launcher, StartMode};
use crate::raster::{RasterOptions, RasterRenderer};
use crate::render::{FrameLayout, Viewport};
use crate::{ArtOptions, MainWindow, clock_menu, host, settings_writer::SettingsWriter};
use engine_common::{ClockEventKind, Settings};
use files::Drawing;
use scenario_clock::creature_art::{Artwork, Pose, Sprite};
use scenario_clock::{ActivityOutlook, ClockActivity};
use slint::{ComponentHandle, Image, Model};
use spacewars_control::{UiAction, UiControl};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, RwLock};

type Drawings = [Drawing; Sprite::ALL.len()];

impl ArtOptions {
    fn sprite(&self) -> Sprite {
        Sprite::ALL[self.selected as usize]
    }

    // Both panes sample the same pose. A peck alternates the two drawings.
    fn sample(&self, tick: usize) -> (usize, Pose) {
        let mut pose = Pose {
            left: self.mirrored,
            accessory: self.accessory,
            light_background: self.light,
            ..Pose::default()
        };
        let mut index = self.selected as usize;
        if self.playing {
            let phase = tick % 40;
            let pulse = libm::sinf((tick % 12) as f32 * std::f32::consts::TAU / 12.0);
            match self.sprite() {
                Sprite::Duck if phase < 16 => pose.stride = ((phase / 2) % 2) as f32,
                Sprite::Duck if phase < 32 => pose.lean = 1.0 - (phase as f32 - 24.0).abs() / 8.0,
                Sprite::Duck => pose.tucked = true,
                Sprite::Crow | Sprite::Magpie => pose.wing = Some(pulse),
                Sprite::CrowPeck | Sprite::MagpiePeck if phase % 20 >= 10 => index -= 1,
                Sprite::NeonTetra
                | Sprite::ZebraDanio
                | Sprite::Corydoras
                | Sprite::Spider
                | Sprite::Sheep
                | Sprite::Spaceling => {
                    pose.motion = Some((tick % 40) as f32 * std::f32::consts::TAU / 40.0);
                }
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

fn show_status(window: &MainWindow, drawings: &Drawings, options: &ArtOptions) {
    let index = options.selected as usize;
    let drawing = &drawings[index];
    let name = drawing.sprite.filename();
    let (w, h) = drawing.sprite.dimensions();
    window.set_art_filename(format!("{name}   ·   {w} × {h} pixels").into());
    let pair = options.playing && matches!(drawing.sprite, Sprite::CrowPeck | Sprite::MagpiePeck);
    let error = drawings[index - usize::from(pair)..=index]
        .iter()
        .rev()
        .find_map(|d| d.error.as_ref().map(|e| (d.sprite.filename(), e)));
    let (colors, shape) = drawing.changes();
    window.set_art_warning(error.is_some() || shape > 0);
    let status = if let Some((file, error)) = error {
        format!("Could not load {file}. Keeping the last good drawing. {error}")
    } else if shape > 0 {
        format!(
            "Updated. {shape} {} changed the outline. Check spacing and accessories.",
            if shape == 1 { "pixel" } else { "pixels" }
        )
    } else if colors > 0 {
        format!(
            "Updated. {colors} {} recolored. The outline matches the original.",
            if colors == 1 { "pixel" } else { "pixels" }
        )
    } else {
        match drawing.sprite {
            Sprite::NeonTetra | Sprite::ZebraDanio | Sprite::Corydoras => {
                "Paint the fish facing right. The first five columns move with the tail."
            }
            Sprite::Sheep => {
                "Paint the fleece and face facing right. Animate to see the sheep jump."
            }
            Sprite::Spider => {
                "Switch on Animate to check the stride or see the spider swing on silk."
            }
            Sprite::Spaceling => {
                "Animate to run and wave. Turn off Follow pilot to see the whole clock."
            }
            _ => "Matches the original. Save or export over this PNG to see your edits here.",
        }
        .into()
    };
    window.set_art_status(status.into());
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

pub(crate) fn folder(explicit: Option<&Path>, config: &Path) -> PathBuf {
    // The portable Windows release includes both the shortcut and a ready
    // to edit folder. Installed applications use the user's writable directory.
    let portable = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_owned))
        .filter(|dir| dir.join("clock-art.cmd").is_file());
    let path = explicit
        .map(Path::to_owned)
        .unwrap_or_else(|| portable.as_deref().unwrap_or(config).join("Clock Art"));
    std::path::absolute(&path).unwrap_or(path)
}

struct Studio {
    folder: PathBuf,
    drawings: Drawings,
    controls: host::SharedScenarioControls,
    renderer: RasterRenderer,
    tick: usize,
    follow_pilot: bool,
}

impl Studio {
    fn update(&mut self, window: &MainWindow, force: bool) {
        let visible = window.get_art_visible();
        let active = window.get_art_local() || window.get_art_trial();
        let mut dirty = force;
        if visible || active {
            for drawing in &mut self.drawings {
                dirty |= drawing.refresh(&self.folder);
            }
        }
        if dirty {
            self.controls.borrow_mut().clock_art =
                active.then(|| scenario_clock::creature_art::Pack {
                    drawings: self.drawings.iter().filter_map(Drawing::loaded).collect(),
                    follow_pilot: self.follow_pilot,
                });
        }
        // Resizing a paused Clock can end a visit without a PNG changing.
        if visible {
            let note = match self.new_visit(window) {
                Some(ActivityOutlook::Refused(why)) => why.text(),
                _ => "",
            };
            if window.get_art_visit_note() != note {
                window.set_art_visit_note(note.into());
            }
        }
        if visible && dirty {
            show_status(window, &self.drawings, &window.get_art_options());
            if force {
                self.tick = 0;
            }
            self.draw(window);
        }
    }

    fn draw(&mut self, window: &MainWindow) {
        let options = window.get_art_options();
        let (index, pose) = options.sample(self.tick);
        self.tick = (self.tick + 1) % 120;
        let drawing = &self.drawings[index];
        window.set_art_original(image(&mut self.renderer, &drawing.original, pose));
        window.set_art_draft(image(&mut self.renderer, &drawing.draft, pose));
    }

    fn apply(&mut self, window: &MainWindow) {
        // Keep the trial camera fixed while browsing other drawings. It
        // changes only on Try, and never becomes part of the saved pack.
        let options = window.get_art_options();
        self.follow_pilot =
            window.get_art_trial() && options.sprite() == Sprite::Spaceling && options.follow;
        self.update(window, true);
        if let Some(clock) = clock_menu::settings(window) {
            clock_menu::publish(window, &clock);
        }
    }

    /// Only a new visitor needs admission. Keep the same player or the same
    /// school when the artist edits a creature that is already in the room.
    fn new_visit(&self, window: &MainWindow) -> Option<ActivityOutlook> {
        if window.get_launcher_visible() {
            return None;
        }
        let controls = self.controls.borrow();
        let activity = visit(window);
        let present = controls.clock_state().is_some_and(|s| match activity {
            ClockActivity::PlayDuck(_) => s.player_duck.is_some(),
            ClockActivity::Event(ClockEventKind::Crow) => s.crow.is_some(),
            ClockActivity::Event(ClockEventKind::Coins) => s.coins.is_some(),
            ClockActivity::Event(ClockEventKind::Aquarium) => s.aquarium.is_some(),
            ClockActivity::Event(ClockEventKind::Spider) => s.spider.is_some(),
            ClockActivity::Event(ClockEventKind::CountingSheep) => {
                s.event_kind == Some(ClockEventKind::CountingSheep)
            }
            ClockActivity::PreviewSpaceling => s
                .stranded
                .as_ref()
                .is_some_and(|visit| visit.spaceling.is_some()),
            _ => false,
        });
        if present {
            None
        } else {
            controls.clock_activity_outlook(activity)
        }
    }

    fn try_in_clock(&mut self, window: &MainWindow) {
        let visitor_ready = window.get_art_visit_note().is_empty()
            && matches!(self.new_visit(window), Some(ActivityOutlook::Ready(_)));
        window.set_art_visible(false);
        window.set_art_trial(true);
        self.apply(window);
        if window.get_launcher_visible() {
            return;
        }
        let mut controls = self.controls.borrow_mut();
        if visitor_ready && controls.request_clock_activity(visit(window)) {
            window.set_clock_controls_pending(true);
        } else {
            controls.request_resume();
        }
    }
}

/// Use the normal Clock activities so each creature appears in its own context.
pub(crate) fn visit(window: &MainWindow) -> ClockActivity {
    match window.get_art_options().sprite() {
        Sprite::Duck => ClockActivity::PlayDuck(1),
        Sprite::Crow | Sprite::CrowPeck => ClockActivity::Event(ClockEventKind::Crow),
        Sprite::Magpie | Sprite::MagpiePeck => ClockActivity::Event(ClockEventKind::Coins),
        Sprite::NeonTetra | Sprite::ZebraDanio | Sprite::Corydoras => {
            ClockActivity::Event(ClockEventKind::Aquarium)
        }
        Sprite::Spider => ClockActivity::Event(ClockEventKind::Spider),
        Sprite::Spaceling => ClockActivity::PreviewSpaceling,
        Sprite::Sheep => ClockActivity::Event(ClockEventKind::CountingSheep),
    }
}

fn warn(window: &MainWindow, message: String) {
    window.set_art_warning(true);
    window.set_art_status(message.into());
}

pub(crate) fn install(
    window: &MainWindow,
    folder: PathBuf,
    launcher: Rc<Launcher>,
    controls: host::SharedScenarioControls,
    settings: Arc<RwLock<Settings>>,
    writer: SettingsWriter,
) {
    window.set_art_folder(folder.to_string_lossy().as_ref().into());
    window.set_art_local(settings.read().unwrap().local_clock_art);
    window.set_art_options(ArtOptions {
        follow: true,
        ..Default::default()
    });
    let studio = Rc::new(RefCell::new(Studio {
        folder,
        controls,
        drawings: Sprite::ALL.map(Drawing::new),
        renderer: RasterRenderer::new(),
        tick: 0,
        follow_pilot: false,
    }));
    studio.borrow_mut().update(window, true);
    let weak = window.as_weak();
    let state = studio.clone();
    window.on_art_open(move || {
        let Some(window) = weak.upgrade() else { return };
        if window.get_install_fenced() || window.get_launcher_busy() {
            return;
        }
        let mut state = state.borrow_mut();
        let result = export(&state.folder);
        if window.get_art_groups().row_count() == 0 {
            library::load_icons(&window, &mut state.renderer);
        }
        window.set_art_focus(library::show(&window, window.get_art_options().sprite()));
        window.set_art_visible(true);
        state.update(&window, true);
        if let Err(e) = result {
            warn(&window, format!("Could not create the missing PNGs. {e}"));
        }
    });

    let weak = window.as_weak();
    let state = studio.clone();
    window.on_art_select(move |local| {
        let Some(window) = weak.upgrade() else { return };
        window.set_art_trial(false);
        window.set_art_local(local);
        state.borrow_mut().apply(&window);
        let snapshot = {
            let mut settings = settings.write().unwrap();
            settings.local_clock_art = local;
            settings.clone()
        };
        writer.save(snapshot);
    });

    let weak = window.as_weak();
    let state = studio.clone();
    window.on_art_end_trial(move || {
        let Some(window) = weak.upgrade() else { return };
        window.set_art_visible(false);
        if window.get_art_trial() {
            window.set_art_trial(false);
            state.borrow_mut().apply(&window);
        }
    });

    let weak = window.as_weak();
    let state = studio.clone();
    window.on_art_command(move |id| {
        let Some(window) = weak.upgrade() else { return };
        if !window.get_art_visible() || window.get_install_fenced() || window.get_launcher_busy() {
            return;
        }
        window.set_art_focus(id);
        let mut options = window.get_art_options();
        match id {
            library::ANIMATE => options.playing = !options.playing,
            library::MIRROR => options.mirrored = !options.mirrored,
            library::ACCESSORY => options.accessory = !options.accessory,
            library::LIGHT => options.light = !options.light,
            library::FOLDER => {
                if let Err(e) = open_folder(&state.borrow().folder) {
                    warn(&window, format!("Could not open the folder. {e}"));
                }
                return;
            }
            library::TRY => {
                state.borrow_mut().try_in_clock(&window);
                if window.get_launcher_visible() {
                    launcher.start(StartMode::ArtTrial);
                }
                return;
            }
            library::BACK => return window.set_art_visible(false),
            library::FIRST_TAB if options.sprite() == Sprite::Spaceling => {
                options.follow = !options.follow;
            }
            _ => library::select(&window, &mut options, id),
        }
        window.set_art_options(options);
        state.borrow_mut().update(&window, true);
    });

    let weak = window.as_weak();
    let state = studio.clone();
    window.on_art_refresh(move || {
        if let Some(window) = weak.upgrade() {
            state.borrow_mut().update(&window, false);
        }
    });
    let weak = window.as_weak();
    window.on_art_animate(move || {
        if let Some(window) = weak.upgrade() {
            studio.borrow_mut().draw(&window);
        }
    });
}
