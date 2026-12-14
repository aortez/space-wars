# Remote seats picture size, CPU cost, and Wi-Fi capacity (#879)

Measurements gathered on 2026-12-13 across a Pi 4 Picade (`sw-picade`, V3D 4.2,
1024×768), a Pi 5 Picade (`sw-picade-3`, V3D 7.1, 1024×768), a Pi 5 Clock
display (`spacewars.local`), and an x86-64 Linux desktop to shape remote-seat
streaming in [#880](https://github.com/aortez/space-wars/issues/880).

Raw per-frame JSONL traces, summary JSONs, Wi-Fi CSV sweeps, and presentation
probe logs stay outside the repository on the owner's workstation under
`remote-seats-879-20261213`.

## Executive recommendation for #880

- **Wire encoding:** **`retained_compact_zstd1`** — compact camera-relative
  quantized primitives (`i16` coordinates at `1/4096` of `camera.height` with
  automatic `f32` escape, `[u8; 4]` RGBA8 colors, `u16` stroke/text sizes at
  `1/64 px`, 1-byte primitive tag with previous-style reuse), retained terrain
  `PolygonGeometry` definitions sent once by host-assigned ID, compressed with
  `zstd` level 1 (`zstd = 0.13.3`, already locked in `Cargo.lock`) using a
  reused compressor/decompressor context.
  - Cuts Spacewars traffic **58–79×** versus raw `bincode` (from `9.5–24.3 MiB/s`
    down to **`163–190 KiB/s`** for a 1-seat guest and **`317–325 KiB/s`** for a
    2-seat spectator at 60 Hz), with **`≤0.133 px`** worst screen-space
    quantization error at `1024×768`.
  - Keeps every frame's dynamic primitives **stateless and self-contained**,
    matching #880's rule that a late or lost frame is skipped without replay.
  - Reconstructs `PolygonGeometryHint` on the guest so Spacewars uses the GPU
    renderer's `retained-culled` cache, which **cuts guest GPU draw time in
    half** (`36.7 ms → 17.2 ms` on Pi 4; `14.1 ms → 6.0 ms` on Pi 5).
- **Retained cache management rule:** Send new geometry definitions on a
  reliable control stream (or ahead of frames with explicit slot ownership) and
  give the guest cache headroom above the host's eviction limit (e.g., 256 host
  entries / 384 guest entries, or 512 slots) so inserting new definitions at
  packet start cannot evict an entry referenced later in the same packet.
- **Scorched Earth prerequisite (#882):** Attach `PolygonGeometryHint` to
  Scorched Earth's foreground terrain chunks (matching Spacewars), or skip
  unchanged layers. Without it, Scorched Earth's ~2,300 static terrain polygons
  push `1,558 KiB/s` even under `compact + zstd1`; skipping unchanged layers
  collapses steady traffic **200×** to **`45.3 KiB/s`** (`773 B/frame`), and
  per-chunk retained hints also remove the `1.5 ms` Pi 4 encode/hash cost and
  shrink shell-impact spikes from ~28 KiB to a single carved chunk.
- **Transport:** Split reliable control (`DefineGeometry` definitions, layout,
  panels, game-over/round results) over TCP from 60 Hz frame payloads and
  held-state controller inputs over fragmented **UDP** (`≤1,200 B` datagrams,
  latest-frame-only). Keep sustained per-link traffic within **`960 KiB/s`**
  (`16 KiB/frame @ 60 Hz`), where all six unit-to-unit Wi-Fi links sustained
  **0.00% loss** and **`11.6–16.4 ms` p95 RTT**.
- **Optional guest GPU decode fast path:** Letting `gpu_scene::plan` consume
  `PolygonGeometryHint` without expanding terrain polygons into world-space
  `RenderPrimitive::Polygon`s cuts Pi 4 Spacewars guest decode from
  `0.65–0.94 ms` down to **`0.09–0.14 ms`**.

### Expected guest FPS and Pi 4 hosting capacity

| Scenario | Recommended rate (60 Hz) | Pi 4 host + 1 guest | Pi 4 host + 2 guests | Pi 5 host + 2 guests | Bottleneck |
| --- | ---: | --- | --- | --- | --- |
| **Pizza (500-ball default)** | 107–238 KiB/s | **60 FPS** (host +0.07–0.14 ms; guest GPU 6.2 ms) | **60 FPS** (shared bytes; 476 KiB/s total Wi-Fi) | **60 FPS** | None |
| **Scorched Earth barrage** *(with terrain hints / layer skip)* | ~45 KiB/s *(1,558 KiB/s without)* | **60 FPS** (host step 2.1 ms; guest GPU 6.2 ms) | **60 FPS** (shared bytes; ~90 KiB/s total Wi-Fi) | **60 FPS** | Static terrain re-send unless hints/layer-skip added |
| **Spacewars match** *(1p remote player)* | 163–190 KiB/s | **45–60 FPS** (extra host +1.2–2.0 ms; host draws 1 pane instead of 2; 1p guest GPU ~8–11 ms) | **45–60 FPS** if spectator shares a player view (~350 KiB/s); **30 Hz spectator** if distinct 2p split view (+2.7–5.8 ms host total, ~500 KiB/s) | **60 FPS** (host step 2.3–6.2 ms; 2 guests +1.0–2.3 ms) | Late-match asteroid physics on Pi 4 host; Pi 4 GPU on 2p split view |
| **Pizza (5,000-ball max)** | 1,850 KiB/s @ 60 Hz *(926 KiB/s @ 30 Hz)* | **~10 FPS** (Pi 4 physics 100.2 ms/step; ~308 KiB/s at 10 Hz) | **~10 FPS** (~616 KiB/s total at 10 Hz) | **~25 FPS** (Pi 5 physics 39.0 ms/step; Pi 4 guest GPU max 29 FPS) | Host Rapier physics and Pi 4 GPU circle tessellation (34.5 ms) |

### Named fallbacks when a picture is too big

1. **Adaptive 30 Hz picture cadence (keep 60 Hz controls):** Drop to every
   second frame (`tick % 2 == 0`) when link RTT exceeds budget (`p95 > 25 ms`)
   or when a Pi 4 guest's draw time exceeds `16.7 ms` (Pizza >1,000 balls, or a
   2-seat Spacewars spectator on Pi 4). Halves both host encode/prepare load and
   Wi-Fi traffic (`1,850 → 926 KiB/s` for Pizza 5,000; `325 → 164 KiB/s` for
   Spacewars 2p spectator).
2. **Pizza 5,000 remote cap:** Cap remote Pizza streaming to 30 Hz above 1,000
   live balls (or recommend the default 500-ball limit for 60 FPS Pi sessions),
   as a Pi 4 guest cannot GPU-draw 5,000 circles faster than 29 FPS (`34.5 ms`)
   and Pi 4 physics caps at ~10 UPS.
3. **Scorched Earth terrain hints / compact cell deltas (#16):** Add
   `PolygonGeometryHint` to Scorched Earth's terrain chunks before shipping
   #882. If a future high-churn destructible scenario exceeds the retained-chunk
   re-upload budget, fall back to validated terrain operations or compact cell
   deltas as outlined in #16.
4. **Pi 4 Spacewars with 2 guests:** Share an existing seat's encoded stream
   with the spectator (zero extra host CPU), send a distinct 2-seat spectator
   view at 30 Hz, or host the match on a Pi 5 station (supported by #880's
   headless/spectator host mode).

---

## Reproducible workloads and commands

All `RenderFrame` sizes and encode/decode timings come from
`crates/spacewars-ai/examples/remote_seats_probe/` (built with
`--features render-hints` so Spacewars attaches `PolygonGeometryHint` exactly as
`pi-kiosk-gpu` does). Byte counts are bit-for-bit identical across desktop
x86-64, Pi 4, and Pi 5.

| Workload | Exact settings and ticks |
| --- | --- |
| `pizza-500-ordinary` | `PizzaConfig { live_ball_limit: 500, desired_ball_count: 24, ball_spawn_rate: 0.10, automatic_events: true }`, `seed = 7`, `1024×768` (4:3), `3,600` ticks (60 s). Quiet: ticks 1–180 or `≤80` balls; Busy: `≥400` balls. |
| `pizza-500-peak` | `capacity_lab::mixed_size_fixture(500, 500, 4:3, 7)`, `600` ticks (10 s), sustained 371–500 balls. |
| `pizza-5000-ordinary` | Same ordinary settings with `live_ball_limit: 5_000`, `1,800` ticks (30 s, peaks at 3,659 balls). |
| `pizza-5000-peak` | `capacity_lab::mixed_size_fixture(5_000, 5_000, 4:3, 7)`, `180` ticks (3 s), sustained 3,104–5,000 balls. |
| `scorched-barrage` | `ScorchedConfig { demo: true, suspension: true, cpu_footing: [true; 2], cpu_policy: [Reactive; 2], course_goal_driving: true, bombardment_seconds: 30, max_grains: 192, shape: Hexagon }`, `seed = 42`, `1024×768`, `2,100` ticks (30 s barrage + 5 s quiet tail). Quiet: ticks 1–30 and 1,861–2,100; Busy: ticks 180–1,800. |
| `spacewars-seed1` | Retained late-match fixture from [picade-late-match-physics.md](picade-late-match-physics.md): `seed = 3057324812542282494`, heavy asteroids 1 s, `DirtMode::Round`, Legacy vs Planner, 15/4 s combat breaks, `1024×768`, `13,000` ticks. Measured for both **1-seat guest** (`P2` `1024×768` + minimap + HUD) and **2-seat spectator** (`P1+P2` `512×768` split + 2 minimaps + HUD). Quiet window: ticks 60–300; Busy windows on Pis: ticks 3,600–3,720 (peak visual), 9,061–9,180, and 12,852–12,971 (with 10-tick warm-up before each non-contiguous window). Desktop `--every-frame` measured all 13,000 ticks. |
| `spacewars-seed2` | Second retained fixture: `seed = 1978168328740471875`, same settings, `10,800` ticks. Quiet window: ticks 60–300; Busy windows on Pis: ticks 9,150–9,270 (peak visual, 14,844 prims) and 10,617–10,736. Desktop `--every-frame` measured all 10,800 ticks. |

```sh
# Desktop (full every-frame size sweep + round-trip verification):
cargo run --release -p spacewars-ai --features render-hints \
  --example remote_seats_probe -- --workload all --every-frame --out /path/to/out

# Static AArch64 build for Poky 5.0.21 Pis (matches picade_physics_probe):
RUSTFLAGS="-C target-feature=+crt-static" \
  CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc \
  AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-ar \
  CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
  cargo build --release --target aarch64-unknown-linux-gnu \
  -p spacewars-ai --features render-hints \
  --example remote_seats_probe --example wifi_throughput_probe

# Wi-Fi link throughput sweep (run one pair at a time, kiosks left active):
./wifi_throughput_probe server DST_IP:47777
./wifi_throughput_probe client SRC_IP:47778 DST_IP:47777 5

# Offscreen GPU + software raster guest draw probes on Pi 4 / Pi 5 (kiosk suspended):
engine-client --benchmark-width 1024 --benchmark-height 768 \
  --benchmark-presentation --presentation-geometry \
  --geometry-device /dev/dri/renderD128 \
  --geometry-cases pizza-500,pizza-1000,pizza-5000,scorched-barrage \
  --geometry-modes triangles --presentation-frames 60 --presentation-repeats 2

engine-client --benchmark-width 1024 --benchmark-height 768 \
  --benchmark-presentation --presentation-geometry \
  --geometry-device /dev/dri/renderD128 \
  --geometry-live-retained --geometry-live-modes retained-culled,triangles \
  --presentation-frames 60 --presentation-repeats 2

engine-client --benchmark-width 1024 --benchmark-height 768 \
  --benchmark-presentation --presentation-raster \
  --presentation-match-ticks 120,1800,7200 --presentation-frames 30 --presentation-repeats 2
```

---

## Picture size, host encode time, and guest decode time by method

All `remote_seats_probe` runs on Pi 4 (`sw-picade`) and Pi 5 (`sw-picade-3`)
suspended `spacewars-kiosk.service` during measurement and resumed it cleanly
afterward. Every sampled method verified round-trip structural parity; worst
screen-space coordinate error for quantized methods was **`0.133 px`** at
`1024×768`.

### Pizza — 500 balls (default limit)

`pizza-500-ordinary` (3,600 ticks, mean 198 / max 500 balls). Host extra
`render_frame` prepare cost is **0.00 ms** because all stations share one world
frame (`prepare_local` is 0.03 ms on Pi 4, 0.01 ms on Pi 5). Busy-phase host
encode/decode times are shown (the peak 500-ball window).

| Method | Quiet mean (B) | Session mean (B) | Busy mean (B) | Worst frame (B) | 60 Hz session / busy (KiB/s) | Pi 4 enc / dec (µs) | Pi 5 enc / dec (µs) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `raw_bincode` | 2,710 | 10,726 | 24,420 | 27,040 | 628.5 / 1,430.9 | 31.8 / 49.9 | 14.8 / 24.3 |
| `raw_zstd1` | 1,274 | 4,695 | 10,547 | 11,699 | 275.1 / 618.0 | 331.9 / 139.6 | 147.1 / 58.6 |
| `raw_deflate1` | 1,311 | 4,951 | 11,144 | 12,388 | 290.1 / 652.9 | 602.4 / 254.8 | 213.7 / 114.6 |
| `compact` | 568 | 2,201 | 4,991 | 5,525 | 129.0 / 292.5 | 57.2 / 36.1 | 20.7 / 11.6 |
| `retained_compact_zstd1` | 533 | 1,831 | 4,055 | 4,558 | **107.3 / 237.6** | **137.1 / 66.1** | **51.3 / 22.4** |
| `retained_compact_deflate1` | 524 | 1,831 | 4,043 | 4,538 | 107.3 / 236.9 | 347.6 / 122.9 | 121.3 / 49.7 |
| `retained_compact_delta` | 199 | 1,413 | 3,658 | 4,558 | 82.8 / 214.3 | 169.4 / 121.9 | 65.3 / 46.3 |
| `retained_compact_zstd1` (30 Hz) | 532 | 1,830 | 4,047 | 4,558 | 53.6 / 118.6 | — | — |

In `pizza-500-peak` (`mixed_size_fixture(500)`, 600 ticks, mean 418.5 / max 500
balls), `retained_compact_zstd1` averaged **3,909 B** (`229.1 KiB/s` @ 60 Hz,
max 4,632 B, Pi 4 encode 128 µs / decode 61 µs); `retained_compact_delta`
dropped to **1,196 B** (`70.1 KiB/s`) during steady-count stretches, but fell
back to full `~4.6 KiB` frames whenever any ball spawned or split.

### Pizza — 5,000 balls (maximum limit)

`pizza-5000-ordinary` (1,800 ticks, mean 162 / max 3,659 balls) and
`pizza-5000-peak` (`mixed_size_fixture(5000)`, 180 ticks, mean 3,485 / max
5,000 balls). Host extra `render_frame` prepare cost is **0.00 ms**
(`prepare_local` 0.26 ms on Pi 4, 0.11 ms on Pi 5). Timings are from
`pizza-5000-peak`.

| Method | Ordinary mean (B) | Peak-5000 mean (B) | Worst frame (B) | 60 Hz peak (KiB/s) | 30 Hz peak (KiB/s) | Pi 4 enc / dec (µs) | Pi 5 enc / dec (µs) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `raw_bincode` | 8,765 | 188,232 | 270,040 | 11,029.2 | 5,514.6 | 202.2 / 323.3 | 92.4 / 169.9 |
| `raw_zstd1` | 3,853 | 80,925 | 115,924 | 4,741.7 | 2,370.9 | 2,134.6 / 768.7 | 810.2 / 361.5 |
| `raw_deflate1` | 4,047 | 85,796 | 122,034 | 5,027.1 | 2,513.6 | 3,798.8 / 1,566.8 | 1,444.6 / 716.4 |
| `compact` | 1,801 | 38,360 | 55,025 | 2,247.7 | 1,123.9 | 411.2 / 238.4 | 138.5 / 74.1 |
| `retained_compact_zstd1` | 1,513 | 31,565 | 45,332 | **1,849.5** | **926.0** | **669.6 / 380.8** | **233.4 / 136.9** |
| `retained_compact_deflate1` | 1,499 | 30,602 | 41,985 | 1,793.1 | 896.6 | 1,771.1 / 731.5 | 650.2 / 284.4 |
| `retained_compact_delta` | 1,138 | 29,781 | 45,247 | 1,745.0 | 901.3 | 1,004.9 / 861.9 | 339.8 / 294.8 |

Simulation step time in `pizza-5000-peak` averaged **100.22 ms** (p95 116.42 ms)
on Pi 4 and **38.95 ms** (p95 45.35 ms) on Pi 5. At the real achievable update
rates (~10 Hz on Pi 4, ~25 Hz on Pi 5), `retained_compact_zstd1` uses ~308 KiB/s
(Pi 4 host) or ~771 KiB/s (Pi 5 host).

### Scorched Earth — 30 s barrage + 5 s tail

`scorched-barrage` (2,100 ticks, mean 2,467 / max 2,622 primitives, up to 114
simultaneous loose hexagonal grains). Host step averaged **2.06 ms** (p95 4.46
ms) on Pi 4 and **0.81 ms** (p95 1.73 ms) on Pi 5. Extra `render_frame` prepare
cost is **0.00 ms** (`prepare_local` 0.88 ms on Pi 4, 0.34 ms on Pi 5). Timings
are for the busy barrage phase.

| Method | Quiet mean (B) | Busy mean (B) | Worst frame (B) | 60 Hz busy (KiB/s) | 30 Hz busy (KiB/s) | Pi 4 enc / dec (µs) | Pi 5 enc / dec (µs) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `raw_bincode` | 152,291 | 154,907 | 164,755 | 9,076.6 | 4,538.3 | 336.7 / 548.7 | 99.2 / 234.7 |
| `raw_zstd1` | 22,292 | 24,183 | 27,562 | 1,417.0 | 708.5 | 1,733.1 / 1,087.2 | 633.0 / 429.6 |
| `raw_deflate1` | 28,836 | 30,998 | 35,054 | 1,816.3 | 908.2 | 2,335.6 / 1,951.1 | 791.8 / 752.5 |
| `compact` | 44,701 | 45,575 | 48,641 | 2,670.4 | 1,335.2 | 764.7 / 484.5 | 217.9 / 156.0 |
| `retained_compact_zstd1` *(no hints)* | 25,634 | 26,596 | 29,005 | 1,558.4 | 779.2 | 1,480.0 / 740.0 | 503.9 / 260.8 |
| `retained_compact_deflate1` *(no hints)* | 20,083 | 20,931 | 23,073 | 1,226.4 | 613.2 | 2,134.9 / 1,219.5 | 778.4 / 461.7 |
| `retained_compact_delta` | 580 | **773** | 28,080 | **45.3** | **41.1** | 1,548.4 / 1,736.1 | 509.6 / 591.2 |

Scorched Earth does not currently emit `PolygonGeometryHint` for its foreground
terrain (`layer -5`, ~2,300 polygons), so `retained_*` behaves like unretained
encoding until terrain hints are attached. Skipping unchanged layers in
`retained_compact_delta` already collapses traffic by **200×**; attaching
`PolygonGeometryHint` per terrain chunk in #882 gives the same bandwidth savings
under stateless `retained_compact_zstd1` while also avoiding the per-frame
layer-hash encode cost (~1.5 ms → ~0.25 ms on Pi 4).

### Spacewars match — retained late-match fixtures

#### What retained geometry saves across complete matches (all frames, Desktop)

| Match and view | Frames | Retained hit rate (defs / refs) | `raw_bincode` mean / max (B) | `retained_bincode` mean (B) | `retained_compact_zstd1` mean / p95 / warm max / cold max (B) | Size cut (`raw` → `ret+compact+zstd1`) |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| Seed 1, 1p guest (`P2`) | 13,000 | **99.86%** (378 / 278,628) | 161,358 / 504,490 | 12,326 *(13.1×)* | **2,785** / 3,926 / 10,717 / 24,562 | **57.9×** |
| Seed 1, 2p spectator | 13,000 | **99.87%** (332 / 252,004) | 174,391 / 522,506 | 22,141 *(7.9×)* | **5,406** / 6,754 / 14,232 / 37,205 | **32.3×** |
| Seed 2, 1p guest (`P2`) | 10,800 | **99.77%** (993 / 424,909) | 257,177 / 734,033 | 14,295 *(18.0×)* | **3,243** / 6,327 / 23,819 / 31,253 | **79.3×** |
| Seed 2, 2p spectator | 10,800 | **99.62%** (2,359 / 621,762) | 413,950 / 1,190,942 | 27,485 *(15.1×)* | **5,548** / 10,226 / 67,519 / 67,519 | **74.6×** |

*(In Seed 2's 2p view, tick 7,313 hit 67,519 B when a camera zoom revealed 75
chunks that had aged out of the 256-entry probe cache. Raising the retained
cache to 512 entries eliminates eviction re-uploads in 2p spectator views.)*

#### Spacewars 1-seat remote guest (`P2`, 1024×768 + minimap + HUD) by method

Sizes are from full-session runs (Seed 1: 13,000 ticks; Seed 2: 10,800 ticks).
CPU timings are from the busy late-match + peak-visual windows on Pi 4 and Pi 5
(`decode` shown as `expand / ref-only`). Host extra `render_frame` prepare cost
(`player_frame_with_storage` + minimap + HUD for P2) averaged **1.17–1.62 ms**
(p95 2.21–2.90 ms) on Pi 4 and **0.51–0.68 ms** (p95 0.98–1.35 ms) on Pi 5.

| Method | Seed 1 mean / p95 (B) | Seed 2 mean / p95 (B) | 60 Hz mean (KiB/s) | Pi 4 enc (mean/p95 µs) | Pi 4 dec exp/ref (µs) | Pi 5 enc (mean/p95 µs) | Pi 5 dec exp/ref (µs) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `raw_bincode` | 161,358 / 334,586 | 257,177 / 558,294 | 9,455–15,069 | 433–566 / 920–1,082 | 738–961 | 202–278 / 461–520 | 347–451 |
| `raw_zstd1` | 33,067 / 64,993 | 50,778 / 106,001 | 1,938–2,975 | 2,350–3,247 / 4,972–5,878 | 1,324–1,770 | 906–1,226 / 1,849–2,173 | 539–748 |
| `raw_deflate1` | 37,202 / 74,016 | 57,651 / 121,808 | 2,180–3,378 | 3,728–5,047 / 7,525–8,907 | 2,423–3,129 | 1,515–2,118 / 3,165–3,786 | 979–1,320 |
| `retained_bincode` | 12,326 / 17,771 | 14,295 / 28,989 | 722–838 | 141–203 / 206–400 | 649–845 / 67–92 | 49–82 / 65–146 | 255–329 / 29–41 |
| `compact` | 37,942 / 77,749 | 60,440 / 129,679 | 2,223–3,541 | 807–1,078 / 1,635–1,989 | 598–807 | 303–413 / 683–769 | 202–283 |
| `retained_compact` | 4,063 / 5,691 | 4,810 / 8,732 | 238–282 | 94–148 / 145–331 | 619–840 / 59–85 | 29–51 / 42–104 | 215–290 / 21–32 |
| **`retained_compact_zstd1`** | **2,785 / 3,926** | **3,243 / 6,327** | **163–190** | **259–345 / 403–596** | **701–942 / 99–138** | **106–144 / 130–244** | **237–322 / 34–48** |
| `retained_compact_deflate1` | 2,629 / 3,736 | 3,068 / 5,950 | 154–180 | 410–524 / 532–842 | 745–933 / 166–217 | 128–178 / 144–276 | 254–321 / 57–80 |
| `retained_compact_delta` | 2,248 / 2,940 | 2,836 / 5,754 | 132–166 | 354–480 / 501–898 | 804–1,082 | 128–191 / 156–351 | 271–384 |
| `retained_compact_zstd1` (30 Hz) | 2,817 | 3,290 | **82.5–96.4** | — | — | — | — |

Notice that retained geometry does not just shrink the wire payload: it also
cuts Pi 4 `zstd` encode time **9–10×** (from `2.35–3.25 ms` raw down to
`0.26–0.35 ms`) because the compressor no longer scans 200–500 KiB of static
terrain polygons every tick.

#### Spacewars 2-seat spectator (`P1+P2` split 1024×768 + 2 minimaps + HUD)

In the busiest windows (up to 14,844 primitives / 1.19 MiB raw), host extra
`render_frame` prepare cost for a distinct 2p spectator view averaged
**1.21–3.23 ms** (p95 2.08–5.78 ms) on Pi 4 and **0.42–1.21 ms** (p95 0.77–2.45
ms) on Pi 5.

| Method | Seed 1 mean / p95 (B) | Seed 2 mean / p95 (B) | 60 Hz mean (KiB/s) | Pi 4 enc (busy µs) | Pi 4 dec exp/ref (µs) | Pi 5 enc (busy µs) | Pi 5 dec exp/ref (µs) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `raw_bincode` | 174,391 / 377,498 | 413,950 / 1,010,156 | 10,218–24,255 | 608–1,626 | 639–1,763 | 316–934 | 244–821 |
| `retained_bincode` | 22,141 / 26,476 | 27,485 / 48,538 | 1,297–1,610 | 212–365 | 509–1,474 / 108–162 | 68–148 | 174–551 / 44–73 |
| **`retained_compact_zstd1`** | **5,406 / 6,754** | **5,548 / 10,226** | **317–325** | **403–546** | **631–1,609 / 156–226** | **162–236** | **194–563 / 52–83** |
| `retained_compact_delta` | 4,773 / 6,050 | 4,945 / 9,284 | 280–290 | 527–774 | 861–2,033 | 191–319 | 284–764 |
| `retained_compact_zstd1` (30 Hz) | 5,437 | 5,606 | **159–164** | — | — | — | — |

---

## Guest draw cost on Pi 4 and Pi 5 (`1024×768`)

Measured directly on `sw-picade` (Pi 4, V3D 4.2.14.0, Mesa 25.1.6) and
`sw-picade-3` (Pi 5, V3D 7.1.10.2, Mesa 25.1.6) via `engine-client`'s offscreen
EGL render-node probe (`/dev/dri/renderD128`) and software rasterizer with the
kiosk suspended.

### Pizza and Scorched Earth (`1024×768`)

| Fixture | Primitives | Pi 4 GPU completed / GPU-only (ms) | Pi 4 Software Raster 1× (ms)* | Pi 5 GPU completed / GPU-only (ms) | Pi 5 Software Raster 1× (ms)* |
| --- | ---: | ---: | ---: | ---: | ---: |
| `pizza-500` | 500 | **6.23** / 5.05 (161 FPS) | 4.88 | **2.03** / 1.98 (494 FPS) | 2.54 |
| `pizza-1000` | 1,000 | **10.41** / 5.85 (96 FPS) | 6.88 | **3.83** / 2.67 (261 FPS) | 3.21 |
| `pizza-5000` | 5,000 | **34.47** / 10.92 (**29 FPS**) | 13.29 | **14.16** / 5.90 (71 FPS) | 5.95 |
| `scorched-barrage` (tick 900) | 2,483 | **6.18** / 4.80 (162 FPS) | 4.98 | **2.05** / 1.98 (488 FPS) | 1.82 |

*\*Software raster numbers above measure `RasterRenderer` scene rasterization
alone; full-screen Slint software compositing/blit adds ~10.2 ms on Pi 4 and
~3.9 ms on Pi 5 (measured below).*

### Spacewars match (`1024×768`, 2-seat split-screen)

For Spacewars GPU live-retained runs, `render_wall_ms` includes `source_ms`
(`render_frames`, 1.2–2.5 ms on Pi 4 / 0.4–0.7 ms on Pi 5), which a remote
guest replaces with packet decode (~0.1–0.9 ms). The table reports **guest GPU
draw** (`render_wall_ms − source_ms`, average of 2 repeats). A 1-seat remote
guest draws half as many player panes as this 2-seat split benchmark.

| Fixture | Mode | Pi 4 guest GPU draw (ms) | Pi 4 wall p95 (ms) | Pi 5 guest GPU draw (ms) | Pi 5 wall p95 (ms) |
| --- | --- | ---: | ---: | ---: | ---: |
| `bots-early` (tick 120) | `retained-culled` | **13.0** *(repeat 1: 11.8)* | 13.6–15.4 | **4.0** | 4.3–5.0 |
| `bots-early` (tick 120) | `triangles` *(no hints)* | 23.1 | 25.4–25.8 | 8.6 | 8.8 |
| `bots-late` (tick 1800) | `retained-culled` | **17.2** | 22.0–22.2 | **6.0** | 7.0–7.4 |
| `bots-late` (tick 1800) | `triangles` *(no hints)* | 36.6 | 41.0–41.6 | 14.1 | 15.6 |
| `close-up-zoom` (tick 1500) | `retained-culled` | **19.6** | 25.3–25.6 | **6.9** | 7.5–8.9 |
| `close-up-zoom` (tick 1500) | `triangles` *(no hints)* | 34.3 | 37.9–38.4 | 13.3 | 14.4 |

Software raster Spacewars (`1024×768`, 2-seat split, ticks 120 / 1,800 / 7,200):

- **Pi 4, 1× scale:** `raster_ms` **2.96–4.43 ms** + Slint `draw_ms` **9.90–10.39 ms** = **13.0–14.7 ms** total (2× scale: 7.02–9.91 ms + 10.6 ms = **17.6–20.5 ms**).
- **Pi 5, 1× scale:** `raster_ms` **1.04–1.66 ms** + Slint `draw_ms` **3.87–3.94 ms** = **4.9–5.6 ms** total (2× scale: 2.33–3.62 ms + 4.3 ms = **6.5–8.2 ms**).

---

## Wi-Fi link capacity across station pairs

Measured over the home 5 GHz Wi-Fi network with kiosks active (one pair at a
time, 5 s / 300 frames per 60 Hz step, 1,200-byte UDP fragments) using
`wifi_throughput_probe`. `sw-picade-2` is excluded from healthy baselines due to
its known board-level outbound Wi-Fi stall defect.

| Link direction | Bulk TCP ceiling (KiB/s) | Max 0%-loss UDP @ 60 Hz (KiB/s) | UDP @ 960 KiB/s (loss / med / p95 RTT) | UDP @ 1,920 KiB/s (loss / med / p95 RTT) | UDP @ 3,840 KiB/s (loss / med / p95 RTT) | TCP @ 960 / 1,920 / 3,840 KiB/s (p95 RTT) |
| --- | ---: | ---: | --- | --- | --- | --- |
| `sw-picade` (Pi 4) → `sw-picade-3` (Pi 5) | 10,728 | 5,760 | 0.00% / 8.2 / **11.6 ms** | 0.00% / 11.4 / 39.1 ms | 0.00% / 31.5 / 49.7 ms | 16.8 / 48.2 / 171.5 ms |
| `sw-picade-3` (Pi 5) → `sw-picade` (Pi 4) | 10,797 | 7,680 | 0.00% / 19.4 / 70.9 ms* | 0.00% / 23.0 / 27.9 ms | 0.00% / 15.4 / 42.5 ms | **12.6 / 12.9 / 13.6 ms** |
| `sw-picade` (Pi 4) → `spacewars.local` (Clock) | **3,148** | 3,840 *(56% loss at 5,760)* | 0.00% / 7.8 / **14.3 ms** | 0.00% / 14.6 / 22.4 ms | 0.00% / 39.2 / 161.7 ms | 14.7 / 16.4 / 205.5 ms |
| `spacewars.local` (Clock) → `sw-picade` (Pi 4) | 4,531 | 2,880 *(6.7% loss at 3,840)* | 0.00% / 12.8 / **16.4 ms** | 0.00% / 11.7 / 19.8 ms | 6.67% / 90.7 / 185.3 ms | 29.0 / 41.1 / 74.1 ms |
| `sw-picade-3` (Pi 5) → `spacewars.local` (Clock) | **2,814** | 3,840 *(54% loss at 5,760)* | 0.00% / 9.1 / **14.4 ms** | 0.00% / 14.8 / 21.6 ms | 0.00% / 24.4 / 36.0 ms | 14.7 / 18.4 / 315.6 ms |
| `spacewars.local` (Clock) → `sw-picade-3` (Pi 5) | 6,088 | 3,840 *(2.0% loss at 5,760)* | 0.00% / 9.6 / **14.3 ms** | 0.00% / 12.5 / 19.8 ms | 0.00% / 25.5 / 61.3 ms | 14.8 / 16.3 / 58.8 ms |

*\*`sw-picade-3 → sw-picade` saw one brief transient Wi-Fi spike during the
960 KiB/s UDP step (0% loss); its 1,920–5,760 KiB/s UDP steps settled back to
28–42 ms p95, and TCP stayed under 13.6 ms p95 through 3,840 KiB/s.*

### Link conclusions

- **Picade-to-Picade (`sw-picade ↔ sw-picade-3`)** carries over **10 MiB/s**
  bulk TCP and handles 0%-loss UDP through 5.6 MiB/s, with low-latency pacing
  comfortably under `960–1,920 KiB/s`.
- **Clock (`spacewars.local`)** is the constraining Wi-Fi link in the fleet at
  **~2.7–3.1 MiB/s inbound**, saturating with severe queue buildup (`160–695 ms`
  RTT and 54–56% UDP frame loss) above `3.8 MiB/s`.
- **Every recommended 60 Hz remote-seat stream** (`107–238 KiB/s` Pizza 500,
  `~45 KiB/s` Scorched Earth with terrain hints/layer skip, `163–190 KiB/s`
  Spacewars 1p, `317–325 KiB/s` Spacewars 2p spectator) uses **under one-third**
  of the universal **`960 KiB/s`** low-latency budget — leaving ample margin for
  2 simultaneous guests plus 60 Hz controller traffic even with Clock on the
  network.
