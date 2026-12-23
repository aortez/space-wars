//! Side views for the visitors normally drawn with geometric primitives.
//! The first five columns flex about the tail joint on each swimming stroke.
use super::RenderColor;

pub(super) const TETRA: [&str; 10] = [
    "....................",
    "..........bb........",
    "t.......bbbbbb......",
    "tt....bbBBBBBBBBss..",
    ".tTTTTTTTTTTTTTTSKS.",
    ".btbRRRRRRRsssssssss",
    "bb...rrrrrrssSSSSss.",
    "b......rrr..sS......",
    ".............s......",
    "....................",
];

pub(super) const DANIO: [&str; 10] = [
    "....................",
    ".........ggg........",
    "g......ggGGGGg......",
    "gg...NNNNNNNNNNNGgg.",
    ".ggggGGGGGGGGGGGWKG.",
    ".gGgNNNNNNNNNNNNNGGG",
    "gg...GGGGGGGGGGGGGg.",
    "g......NNNNNNNNNg...",
    ".........gg..g......",
    "....................",
];

pub(super) const CORY: [&str; 10] = [
    ".........N..........",
    ".........NNg........",
    "h.......hNNhh.......",
    "hh....hhhhhhhhhNNhh.",
    ".hhh.hhNNhhNNhhNWKg.",
    "..hhhHhNNhhNNhhNNhhh",
    ".hh..HHhhHHhhHHhhHhg",
    "h.....gggggggggggg.g",
    "..........hH......g.",
    "...........h........",
];

// Six pixels per radius. The legs and silk meet behind the abdomen at (6, 6).
pub(super) const SPIDER: [&str; 12] = [
    "....vvvv......",
    "..vvVVVVvv....",
    ".vVVppVVVVv...",
    ".vVpVVpVvvvv..",
    "vVVVVVVvPPPPv.",
    "vVpvVVvPWEPEWv",
    "vVvvVVvPKKPKKv",
    "vvVVVvvvPPPPvv",
    ".vvvvvvvVvvv..",
    ".vVvvvvvvv....",
    "..vvvvvvv.....",
    "....vvv.......",
];

// The helmet and torso are rigid. The shoulders, boots and jetpack are
// animated separately by the pilot renderer, which pivots at (6, 15).
pub(super) const SPACELING: [&str; 20] = [
    "............",
    "....IIII....",
    "...IWWWWI...",
    "..IWWIIIII..",
    "..IWINNNNN..",
    "..IWNWTTBB..",
    "..AINTBBNN..",
    "..AIIKKKKI..",
    "...AIIIIA...",
    "....NNNN....",
    "..IIIAIIII..",
    "..IWIWWIIA..",
    "..AIINNNIA..",
    "..AIINGRIA..",
    "..AIIIIIHA..",
    "..ANNNGNNN..",
    "..AIIOIIIA..",
    "...AAAAAA...",
    "............",
    "............",
];

pub(super) fn color(cell: u8) -> Option<RenderColor> {
    let [r, g, b] = match cell {
        b'.' => return None,
        b'K' => [12, 16, 34],
        b'B' => [33, 99, 130],
        b'b' => [40, 133, 168],
        b'T' => [90, 247, 255],
        b't' => [58, 197, 222],
        b'R' => [255, 53, 69],
        b'r' => [211, 27, 62],
        b'S' => [223, 248, 239],
        b's' => [149, 211, 216],
        b'N' => [26, 53, 94],
        b'g' => [207, 162, 85],
        b'G' => [255, 226, 148],
        b'h' => [177, 137, 96],
        b'H' => [222, 185, 133],
        b'v' => [70, 61, 92],
        b'V' => [107, 90, 141],
        b'p' => [192, 156, 232],
        b'P' => [129, 113, 160],
        b'W' => [255, 251, 211],
        b'E' => [255, 202, 103],
        b'I' => [209, 228, 246],
        b'A' => [108, 138, 174],
        b'O' => [255, 134, 55],
        _ => unreachable!("unknown template color"),
    };
    Some(RenderColor::rgb(
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
    ))
}
