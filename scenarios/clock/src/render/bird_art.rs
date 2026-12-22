//! Editable bird bodies. The studio calls the same drawing functions as
//! Clock, with its own pixels. No edits enter a ClockState or plant query.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sprite {
    Duck,
    Crow,
    CrowPeck,
    Magpie,
    MagpiePeck,
}

impl Sprite {
    pub const ALL: [Self; 5] = [
        Self::Duck,
        Self::Crow,
        Self::CrowPeck,
        Self::Magpie,
        Self::MagpiePeck,
    ];

    pub fn filename(self) -> &'static str {
        match self {
            Self::Duck => "duck.png",
            Self::Crow => "crow.png",
            Self::CrowPeck => "crow-peck.png",
            Self::Magpie => "magpie.png",
            Self::MagpiePeck => "magpie-peck.png",
        }
    }

    fn rows(self) -> &'static [&'static str] {
        match self {
            Self::Duck => &duck::ART,
            Self::Crow => &crow::STANDING,
            Self::CrowPeck => &crow::PECKING,
            Self::Magpie => &magpie::STANDING,
            Self::MagpiePeck => &magpie::PECKING,
        }
    }

    pub fn dimensions(self) -> (usize, usize) {
        let rows = self.rows();
        (rows[0].len(), rows.len())
    }

    pub fn original(self) -> Artwork {
        let color = match self {
            Self::Duck => duck::color,
            Self::Crow | Self::CrowPeck => crow::color,
            Self::Magpie | Self::MagpiePeck => magpie::color,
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
}

impl Artwork {
    pub fn pixels(&self) -> &[Option<RenderColor>] {
        &self.pixels
    }

    /// Row-major from the top left. The dimensions stay fixed.
    pub fn pixels_mut(&mut self) -> &mut [Option<RenderColor>] {
        &mut self.pixels
    }

    /// Zoom out a little for the magpie's coin, which hangs below its beak.
    pub fn preview(&self, pose: Pose) -> RenderFrame {
        let layout = Layout::new(4.0 / 3.0);
        let radius = crate::events::cocoa::DUCK_RADIUS;
        let pixel = match self.sprite {
            Sprite::Duck => radius * duck::PIXEL,
            Sprite::Crow | Sprite::CrowPeck => layout.pitch * crow::PIXEL,
            Sprite::Magpie | Sprite::MagpiePeck => layout.pitch * magpie::PIXEL,
        };
        let height = if pose.accessory && matches!(self.sprite, Sprite::Magpie | Sprite::MagpiePeck)
        {
            24.0
        } else {
            20.0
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
                RenderPoint::new(-20.0 * pixel, -12.0 * pixel),
                RenderPoint::new(20.0 * pixel, 12.0 * pixel),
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
        }
        frame
    }
}
