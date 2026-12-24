//! Editable creature artwork. The studio calls the same drawing functions as
//! Clock, with its own pixels. No edits enter a ClockState or plant query.

use super::*;
mod catalog;
pub use catalog::Sprite;
#[cfg(feature = "art-png")]
pub mod png_io;
mod templates;

/// Only the client rendering the current frame sees this pack. Visitors in
/// different events share the same drawing routines. Outside this scope
/// (including the geometry queries made during a step) they use built-in ink.
#[derive(Debug, Default)]
pub struct Pack {
    pub drawings: Vec<Artwork>,
    /// Only set for an explicit spaceling trial.
    pub follow_pilot: bool,
}

scoped_tls::scoped_thread_local!(static ACTIVE: Pack);

include!(concat!(env!("OUT_DIR"), "/clock_art.rs"));

static BUILT_IN: std::sync::LazyLock<Pack> = std::sync::LazyLock::new(|| {
    Pack::new(
        APPROVED
            .iter()
            .map(|&(sprite, rgba)| Artwork {
                sprite,
                pixels: rgba.iter().copied().map(pixel_color).collect(),
            })
            .collect(),
    )
});

fn rgba(cell: Option<RenderColor>) -> [u8; 4] {
    let c = cell.unwrap_or(RenderColor::CLEAR);
    [c.r, c.g, c.b, c.a].map(|x| (x * 255.0).round() as u8)
}

fn pixel_color([r, g, b, alpha]: [u8; 4]) -> Option<RenderColor> {
    (alpha != 0).then(|| {
        let [r, g, b] = [r, g, b].map(|c| f32::from(c) / 255.0);
        RenderColor::rgb(r, g, b)
    })
}

/// Only rendered frames get defaults. Step-time visibility and geometry
/// queries keep the same procedural shapes regardless of artwork.
pub(super) fn with_defaults<R>(draw: impl FnOnce() -> R) -> R {
    if APPROVED.is_empty() || ACTIVE.is_set() {
        draw()
    } else {
        BUILT_IN.draw_frame(draw)
    }
}

impl Pack {
    pub fn new(drawings: Vec<Artwork>) -> Self {
        Self {
            drawings,
            ..Self::default()
        }
    }

    pub fn draw_frame<R>(&self, draw: impl FnOnce() -> R) -> R {
        ACTIVE.set(self, draw)
    }

    fn lookup(&self, sprite: Sprite) -> Option<&Artwork> {
        self.drawings.iter().find(|a| a.sprite == sprite)
    }
}

/// Frame the actual pilot after lighting the room. When the visit ends,
/// Clock's ordinary camera is already in place on the next frame.
pub(super) fn trial_camera(state: &ClockState, frame: &mut RenderFrame) {
    if ACTIVE.is_set()
        && ACTIVE.with(|pack| pack.follow_pilot)
        && let Some(pilot) = &state.stranded.spaceling
    {
        let at = pilot.motion().position;
        let height = 4.5_f32.max(2.5 / state.aspect_ratio());
        frame.camera = Camera2::new(RenderPoint::new(at.x, at.y), height);
    }
}

impl Sprite {
    /// Procedural visitors retain their usual artwork with no loaded PNG.
    pub(super) fn with_art<R>(self, draw: impl FnOnce(Option<&Artwork>) -> R) -> R {
        if ACTIVE.is_set() {
            ACTIVE.with(|pack| draw(pack.lookup(self).or_else(|| BUILT_IN.lookup(self))))
        } else {
            draw(None)
        }
    }

    pub(super) fn with_ink(
        self,
        color: fn(u8) -> Option<RenderColor>,
        draw: impl FnOnce(&dyn Fn(usize, usize, u8) -> Option<RenderColor>),
    ) {
        self.with_art(|art| {
            let width = self.dimensions().0;
            draw(&|row, col, cell| match art {
                Some(a) => a.pixels[row * width + col],
                None => color(cell),
            });
        });
    }
}

impl Sprite {
    fn rows(self) -> &'static [&'static str] {
        match self {
            Self::Duck => &duck::ART,
            Self::Crow => &crow::STANDING,
            Self::CrowPeck => &crow::PECKING,
            Self::Magpie => &magpie::STANDING,
            Self::MagpiePeck => &magpie::PECKING,
            Self::NeonTetra => &templates::TETRA,
            Self::ZebraDanio => &templates::DANIO,
            Self::Corydoras => &templates::CORY,
            Self::Spider => &templates::SPIDER,
            Self::Spaceling => &templates::SPACELING,
            Self::Sheep => &sheep::ART,
        }
    }

    /// A template stands in for a creature that Clock draws procedurally.
    pub fn uses_template(self) -> bool {
        !matches!(
            self,
            Self::Duck
                | Self::Crow
                | Self::CrowPeck
                | Self::Magpie
                | Self::MagpiePeck
                | Self::Sheep
        ) && BUILT_IN.lookup(self).is_none()
    }

    pub fn original(self) -> Artwork {
        if let Some(drawing) = BUILT_IN.lookup(self) {
            return drawing.clone();
        }
        let color = match self {
            Self::Duck => duck::color,
            Self::Sheep => sheep::color,
            Self::Crow | Self::CrowPeck => crow::color,
            Self::Magpie | Self::MagpiePeck => magpie::color,
            Self::NeonTetra
            | Self::ZebraDanio
            | Self::Corydoras
            | Self::Spider
            | Self::Spaceling => templates::color,
        };
        let pixels = self
            .rows()
            .iter()
            .flat_map(|row| row.bytes().map(color))
            .collect();
        Artwork {
            sprite: self,
            pixels,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Artwork {
    sprite: Sprite,
    pixels: Vec<Option<RenderColor>>,
}

/// A pose sample in the same units as the drawing code. The client supplies
/// a stride and lean from 0 to 1 and a wing beat from -1 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pose {
    pub left: bool,
    pub accessory: bool,
    pub lean: f32,
    pub stride: f32,
    pub tucked: bool,
    pub wing: Option<f32>,
    pub light_background: bool,
    /// Swimming or walking cycle in radians. None holds the neutral pose.
    pub motion: Option<f32>,
}

impl Artwork {
    /// Decode a local edit using the same file rules as a built-in drawing.
    #[cfg(feature = "art-png")]
    pub fn decode(sprite: Sprite, bytes: &[u8]) -> Result<Self, Box<dyn std::error::Error>> {
        let mut draft = sprite.original();
        for (cell, sample) in draft.pixels.iter_mut().zip(png_io::decode(sprite, bytes)?) {
            // Preserve the renderer's exact floats for unchanged template colors.
            if rgba(*cell) != sample {
                *cell = pixel_color(sample);
            }
        }
        Ok(draft)
    }

    pub fn rgba(&self) -> impl Iterator<Item = [u8; 4]> {
        self.pixels.iter().copied().map(rgba)
    }

    pub fn pixels(&self) -> &[Option<RenderColor>] {
        &self.pixels
    }

    /// Row-major from the top left. The dimensions stay fixed.
    pub fn pixels_mut(&mut self) -> &mut [Option<RenderColor>] {
        &mut self.pixels
    }

    /// Draw a strip per color run so a school does not submit a polygon for
    /// every pixel. No run crosses a joint where the tail bends.
    pub(super) fn strips(
        &self,
        joint: usize,
        mut draw: impl FnMut(usize, usize, usize, RenderColor),
    ) {
        let width = self.sprite.dimensions().0;
        for (y, row) in self.pixels.chunks_exact(width).enumerate() {
            let mut x = 0;
            while x < width {
                let start = x;
                x += 1;
                while x < width && x != joint && row[x] == row[start] {
                    x += 1;
                }
                if let Some(color) = row[start] {
                    draw(start, x, y, color);
                }
            }
        }
    }

    /// Zoom out a little for the magpie's coin, which hangs below its beak.
    pub fn preview(&self, pose: Pose) -> RenderFrame {
        let layout = Layout::new(4.0 / 3.0);
        let radius = crate::events::cocoa::DUCK_RADIUS;
        let pixel = match self.sprite {
            Sprite::Duck => radius * duck::PIXEL,
            Sprite::Crow | Sprite::CrowPeck => layout.pitch * crow::PIXEL,
            Sprite::Magpie | Sprite::MagpiePeck => layout.pitch * magpie::PIXEL,
            Sprite::NeonTetra | Sprite::ZebraDanio | Sprite::Corydoras => {
                layout.pitch * aquarium::PIXEL
            }
            Sprite::Spider => layout.pitch / spider::RADIUS_PIXELS,
            Sprite::Spaceling => tanks::SUIT_PIXEL,
            Sprite::Sheep => sheep::PIXEL,
        };
        let height = match self.sprite {
            Sprite::Magpie | Sprite::MagpiePeck if pose.accessory => 24.0,
            Sprite::Spider => 22.0,
            Sprite::Spaceling if pose.accessory => 44.0,
            Sprite::Spaceling => 36.0,
            _ => 20.0,
        };
        let mut frame = RenderFrame::new(Camera2::new(RenderPoint::ZERO, height * pixel));
        let background = if pose.light_background {
            RenderColor::rgb(0.84, 0.90, 0.96)
        } else {
            BACKGROUND_COLOR
        };
        frame.push_primitive(
            BACKGROUND_LAYER,
            rectangle(
                RenderPoint::new(-height * pixel, -height * pixel * 0.5),
                RenderPoint::new(height * pixel, height * pixel * 0.5),
                background,
                None,
            ),
        );
        let (width, height) = self.sprite.dimensions();
        let ink = |row: usize, col: usize, _: u8| self.pixels[row * width + col];
        let feet = Vec2::new(0.0, -(height as f32 * 0.5 + 1.0) * pixel);
        let scarf = pose.accessory.then(|| duck::visitor_scarf_color(0));
        match self.sprite {
            Sprite::Duck => duck::draw(
                &mut frame,
                &duck::Pose {
                    position: feet + Vec2::Y * radius,
                    radius,
                    facing: if pose.left { -1.0 } else { 1.0 },
                    stride: pose.stride,
                    hanging: pose.tucked,
                    lean: pose.lean,
                    hop: 0.0,
                    scarf,
                },
                CREATURE_LAYER,
                &|point| point,
                ink,
            ),
            Sprite::Crow | Sprite::CrowPeck => crow::draw(
                &mut frame,
                &crow::Pose {
                    position: feet,
                    pitch: layout.pitch,
                    facing_right: !pose.left,
                    pecking: self.sprite == Sprite::CrowPeck,
                    wing: pose.wing,
                    lean: pose.lean,
                    hop: 0.0,
                    scarf,
                },
                ink,
            ),
            Sprite::Magpie | Sprite::MagpiePeck => magpie::draw(
                &mut frame,
                &magpie::Pose {
                    position: feet,
                    facing_right: !pose.left,
                    head_down: self.sprite == Sprite::MagpiePeck,
                    wing: pose.wing,
                    carrying: pose.accessory.then_some(layout.pitch),
                },
                layout,
                ink,
            ),
            Sprite::NeonTetra | Sprite::ZebraDanio | Sprite::Corydoras => {
                aquarium::preview(&mut frame, layout, self, pose);
            }
            Sprite::Spider => spider::preview(&mut frame, layout, self, pose),
            Sprite::Spaceling => tanks::preview_pilot(&mut frame, self, pose),
            Sprite::Sheep => sheep::preview(&mut frame, pose, ink),
        }
        frame
    }
}

#[test]
fn every_canvas_fits_its_fallback_and_keeps_geometry_queries_independent() {
    for sprite in Sprite::ALL {
        let (width, height) = sprite.dimensions();
        assert_eq!(sprite.rows().len(), height);
        assert!(sprite.rows().iter().all(|row| row.len() == width));
        assert_eq!(sprite.original().pixels().len(), width * height);
        sprite.with_art(|art| assert!(art.is_none()));
        let check = || sprite.with_art(|art| assert_eq!(art, BUILT_IN.lookup(sprite)));
        with_defaults(check);
        Pack::default().draw_frame(|| with_defaults(check));
        sprite.with_art(|art| assert!(art.is_none()));
    }
}
