//! File names and fixed canvases shared by Clock and the build-time reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sprite {
    Duck,
    Crow,
    CrowPeck,
    Magpie,
    MagpiePeck,
    NeonTetra,
    ZebraDanio,
    Corydoras,
    Spider,
    Spaceling,
}

impl Sprite {
    pub const ALL: [Self; 10] = [
        Self::Duck,
        Self::Crow,
        Self::CrowPeck,
        Self::Magpie,
        Self::MagpiePeck,
        Self::NeonTetra,
        Self::ZebraDanio,
        Self::Corydoras,
        Self::Spider,
        Self::Spaceling,
    ];

    pub fn filename(self) -> &'static str {
        match self {
            Self::Duck => "duck.png",
            Self::Crow => "crow.png",
            Self::CrowPeck => "crow-peck.png",
            Self::Magpie => "magpie.png",
            Self::MagpiePeck => "magpie-peck.png",
            Self::NeonTetra => "neon-tetra.png",
            Self::ZebraDanio => "zebra-danio.png",
            Self::Corydoras => "corydoras.png",
            Self::Spider => "spider.png",
            Self::Spaceling => "spaceling.png",
        }
    }

    pub fn dimensions(self) -> (usize, usize) {
        match self {
            Self::Duck => (13, 8),
            Self::Crow | Self::CrowPeck => (14, 11),
            Self::Magpie | Self::MagpiePeck => (18, 12),
            Self::NeonTetra | Self::ZebraDanio | Self::Corydoras => (20, 10),
            Self::Spider => (14, 12),
            Self::Spaceling => (12, 20),
        }
    }
}
