# Slint FemtoVG output rotation patch

Source: the published `i-slint-renderer-femtovg` 1.13.1 crate, with its original
source, normalized manifest, original manifest and licenses. The workspace and
standalone LinuxKMS backend override this exact version through Cargo patches.

Two local changes support rotated, non-square kiosk displays:

- Keep the canvas at the physical surface dimensions after flushing the
  background for `BeforeRendering`. The upstream notifier branch resets it to
  logical window dimensions, clipping 90/270-degree output even with an empty
  notifier. Window layout and the application's offscreen scene stay logical.
- Record the rendered cardinal output transform before presentation, then undo
  it only when a snapshot is requested. Screenshots use logical coordinates,
  matching software snapshots. The unrotated path keeps its original allocation;
  rotated readbacks allocate one destination buffer. Arbitrary transformations
  retain the previous physical-coordinate behavior. No per-frame copies or
  readbacks are introduced. Screenshot scheduling remains the backend's job.

Pure unit tests cover every pixel/channel of non-square inverse rotations,
transform recognition, invalid inputs and unrotated allocation reuse. The
client's opt-in `--benchmark-presentation --presentation-gpu-ui` fixture checks
physical framebuffer pixels independently of snapshots at 0/90/180/270 degrees,
with and without a notifier and through repeated scene/menu transitions. The
unpatched renderer fails 15 of the 20 rotation cases.

- Avoid redundant full text measurement and per-call coverage allocations
  during `Text` item layout (`fonts.rs` and `itemrenderer.rs`): count lines for
  vertical alignment without measuring widths, use
  `femtovg::TextContext::measure_text_width` when glyph positions are unused,
  skip width measurement on left-aligned wrapped draw lines, and short-circuit
  `FontCache::font` when all ASCII bytes are already known to be covered by the
  primary face. Layout positions, font selection, line breaks and drawn text are
  unchanged.
- Bound FemtoVG's thread-local text shaping LRU caches in `FontCache::default`
  (`fonts.rs`) to 8,192 shaped words and 2,048 shaping runs instead of upstream
  Slint 1.13's 10,000,000 words and 1,000,000 runs. Dynamic 60 Hz telemetry
  strings (such as live training replay captions) otherwise grow the run cache
  by ~1–2 MiB/s up to multiple GiB before LRU eviction begins.

Keep these patches isolated until an upstream version supplies equivalent
fixes. They do not change the selected renderer, geometry policies or timing.
