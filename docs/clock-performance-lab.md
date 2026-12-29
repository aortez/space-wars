# Clock performance lab

Use the existing engine-client headless runner for repeatable CPU measurements,
then use live host timings to find work outside that runner. Neither is a GPU
profiler. In particular, headless throughput is **not displayed FPS**.

The [drain-wall collision profile](water-drain-collision-profile.md) records the
2026-10-02 paired Pi 4 comparison for full Heavy Rain and Meltdown cycles. It
also documents why pausing a game alone does not remove background raster work
when collecting headless measurements alongside the kiosk. Those binaries
predate the rendering optimizations below; their timings retain that scope.

The [drain-splash profile](water-drain-splash-profile.md) compares the selected
varied Lively preset against splash-disabled constructors in otherwise-identical
current code. Its 36 full-event Pi runs show median paired CPU frame-work
changes between -0.5% and +0.3%; small idle differences are comparable in size.
This comparison includes the newer rendering code and retains the raw reports.

The historical managed-floor captures below drew 101 primitives in the ordinary
24-hour face. The current wooden surround, corner lamps and per-cell digit glow
add several hundred primitives; counts also depend on the time and selected
font. Do not use those old timings as a baseline for the current scene. Compare
matching binaries with the fixed fixtures below and retain their metadata.

## Clock grass recovery (#351)

On 2026-12-28 we compared an empty Clock with the
[clipping trial](clock-grass-inspection.md#recovering-a-clipping-351).
The trial starts with one paid seedling in dim light, releases it after one
biology tick and runs at one tick per second. The launch is diagnostic.
In ordinary Clock a bank split can strand a living runner. Recovery uses
the same [settling and payment rules](plants.md#recovery-of-uprooted-grass-349)
in both cases.

The tested source was `181d2ad84358` on the shared grass changes at
`4aae6034`, before rebasing for the PR. The Git blobs for
`grass/residents/clippings.rs` and `grass/residents.rs` under
`scenarios/clock/src` were `921567cedd63` and `985057fc367d`.
All runs used seed 351, events off, the normal theme and 1× raster.
The Linux desktop client under Xvfb used both Winit software and FemtoVG
at **1280×720, 800×600 and 600×900**. We checked viewport and PNG sizes.
With inspection enabled, all six sequences showed loose grass, contact,
the growing tip and the paid root below the digits. The new root appeared
on tick four, with one charge of six nutrients, six water and six energy.

### Live displays

Both Pis used the same temporary AArch64 release client built with the
Yocto toolchain, Rust 1.100.1, `pi-kiosk-gpu`, thin LTO and four client
codegen units. We ran the Clock from the launcher with isolated settings,
muted audio and inspection off. For each LinuxKMS backend we sampled
12 seconds empty, then 12 seconds with `SPACEWARS_CLOCK_GRASS_FIXTURE=recovery-v1`.
Each leg included one screenshot. All four trials peaked at two loose
tissues and one contact, bought one root on tick four and finished with
zero loose tissues and contacts. Controls had no attempts. No run reported
a new seed event or refused light sample.

The table gives medians of the rolling status samples from seconds 1 to 4
after the first poll (six or seven samples per leg). Times are milliseconds.
The two step values compare empty and recovering rooms. The remaining
columns describe recovery. Scene construction, host preparation and KMS
render CPU are separate measurements. Interval p95 is the median of the
reported host interval percentiles.

| Display and backend | Step empty → trial | Scene | Prepare | KMS render CPU | Interval p95 | FPS / UPS |
|---|---:|---:|---:|---:|---:|---:|
| Pi 4 Picade 1024×768, FemtoVG | 0.097 → 0.617 | 0.330 | 0.296 | 4.099 | 17.147 | 59.7 / 60.0 |
| Pi 4 Picade 1024×768, software | 0.081 → 0.454 | 0.271 | 7.549 | 3.261 | 16.917 | 59.4 / 60.0 |
| Pi 5 HyperPixel 800×480, FemtoVG | 0.031 → 0.189 | 0.105 | 0.075 | 1.005 | 16.714 | 60.1 / 60.1 |
| Pi 5 HyperPixel 800×480, software | 0.035 → 0.183 | 0.113 | 2.016 | 2.150 | 16.680 | 60.1 / 60.1 |

From seconds 6 to 12 the median step with the rooted plant was 0.610 and
0.423 ms on Pi 4, 0.183 and 0.188 ms on Pi 5, in the same order. Most of
the difference from empty Clock persisted after the clipping settled.
The comparison includes the whole soil and plant workload. It cannot
isolate the cost of a contact or predict performance at the 64-tissue cap.

### Headless replay

With the installed Clock running again, we ran three pairs on each Pi.
Use the same native viewport as above. The example uses the Picade size.

```sh
./benchmark-clock.sh --seed 351 --cases grass-recovery,idle \
  --width 1024 --height 768 --warmup 2 --seconds 6 --repeats 3
```

Values are medians of three frame-weighted run means in milliseconds.
The final column takes the worst one-second p95 in each run before taking
the median. The measured window includes the purchase and the rooted
resident. Headless preparation draws the CPU raster without a screen flip.

| Target and case | Step | Scene | Prepare | Total | Worst second p95 |
|---|---:|---:|---:|---:|---:|
| Pi 4 idle | 0.059 | 0.214 | 7.864 | 8.144 | 9.318 |
| Pi 4 grass recovery | 0.462 | 0.260 | 7.920 | 8.649 | 10.449 |
| Pi 5 idle | 0.010 | 0.055 | 1.817 | 1.883 | 2.205 |
| Pi 5 grass recovery | 0.127 | 0.070 | 1.852 | 2.049 | 2.690 |

## Exact ARM alpha spans (2026-09-29)

The current lights are real raster work: four translucent shells per lit cell
and twelve circles per corner lamp. A fixed 08:08 Classic-face ablation at 2×
on the workstation took 5.32 ms to rasterize, 2.02 ms without digit glow, and
0.85 ms without either glow or lamps. These intentionally different images
identify cost; they are not proposed visual changes or Pi timings.

Constant-color translucent spans now use AArch64 NEON, when enabled by the
target, to blend sixteen packed RGB pixels at once. Short spans, tails and
other architectures retain scalar blending. The path keeps the same integer
rounding, clipping, layer order, image format and three reusable frame buffers.
It allocates no caches or temporary images and does not change scenario code,
rendering scale, lighting geometry, opacity or update cadence.

Paired **Pi 4 / sw-picade-2** measurements used the release Yocto builds, fixed
24-hour 08:08, seed 7, Classic, 1024×768 logical pixels, two warm-up seconds and
five measured simulated seconds per process. Three independent runs per
case/scale/binary alternated old/new order; the kiosk was paused. The table
shows median per-run mean **CPU raster preparation milliseconds per frame**, not
displayed FPS. These short samples exercise the beginning of each event, not
complete rain/marquee cycles.

| Fixture | 1× before | 1× after | 2× before | 2× after |
| --- | ---: | ---: | ---: | ---: |
| Idle | 8.072 | 6.555 | 27.926 | 21.381 |
| Heavy Rain | 8.521 | 6.988 | 28.557 | 22.069 |
| Marquee (Clock Wave) | 8.701 | 6.969 | 30.000 | 22.816 |
| Digit Slide | 8.125 | 6.615 | 28.096 | 21.667 |

Preparation falls **18–24%** in these fixtures. Buffer clearing remains about
3.4 ms at 2×; this change accelerates blending, not memory fills or Slint/KMS
presentation. The `ondemand` governor was unchanged, frequency endpoints were
1.5 GHz, and temperature endpoints ranged from 72.1°C to 76.9°C. Endpoints are
not continuous throttling telemetry.

Before client SHA-256 (main `26e9d69`):
`bbf04b88a75ce0833ae6c87df0e0ecdad37f52c64bf97b745da293ec726b727f`.
After client SHA-256:
`dbab752dded8c1e620a5bc03df8901b81919d7a0d0c369cdf9a8a462287ab912`.
Raw per-process CSV and environment records are retained locally in
`target/clock-benchmarks/alpha-span.5raEf8Sk/`.

To repeat with retained before/after binaries, run the existing wrapper against
each binary with `--cases idle,rain,marquee,digit-slide --seconds 5 --warmup 2
--scales 1,2 --repeats 3`; alternate binary order for paired comparisons. Neither
binary should share an active rendering workload with the benchmark.

Validation includes exhaustive narrow-rounding checks, every alpha value with
unaligned spans and tails, and the existing raster/Clock suites. The actual
NEON tests were also run on the Pi. A disposable comparator linked the old and
new production rasterizers and checked **540 whole frames byte-for-byte** on
both workstation and Pi: four fonts, nine events, five lifecycle samples, and
1024×768, 2048×1536 and 1600×960 buffers. It found no pixel differences.

After deployment, the Pi 4 reported 43.0 FPS / 60.6 UPS in an idle sample and
39.2 FPS / 59.7 UPS during Heavy Rain, still at 2×. Raster preparation averaged
16.56 ms and 17.83 ms respectively; KMS rendering remained about 6.3 ms.
The HyperPixel Pi 5 reported 60.1 FPS / 60.1 UPS in both idle and rain samples.
These are live rolling-window observations at changing wall times, not matched
before/after scenes or a sustained-frame-rate guarantee. The paired table above
is the controlled comparison. Device screenshots were inspected after updating;
the HyperPixel retained its existing manual-launch preference and rotation.

This is a bounded active-rendering improvement, not a sustained-60-FPS claim
for the Pi 4 at 2×. Unchanged-frame reuse remains a separate opportunity for
idle CPU savings. Caching translucent lighting must respect the changing
pixels underneath it and the existing per-layer integer rounding; flattening
the glow onto an opaque background is not generally equivalent during events.

## Pixel-work and CPU samples (2026-09-29)

Follow-up diagnostics used the same deployed binary above on `sw-picade-2`.
An unprivileged helper sampled the main kiosk thread through Linux
`perf_event_open` at a requested 1 kHz, excluding kernel/hypervisor execution.
No `perf` package, root access, kernel-setting changes, or app deployment was
needed. The ten-second live sample collected **9,445 instruction pointers with
zero lost records**. Symbols came from the matching unstripped Yocto executable
(build ID `098ac89c79778d79a492f7ae6fe8e5a103e87832`). This was an ordinary
changing Clock session, not a fixed-event comparison.

About **49.5%** of live samples were inside `fill_span`, including inlined blend
and fill operations; **39.9%** were specifically attributable to the packed-RGB
blend path. Polygon scan conversion accounted for about **7.8%**, libc `memcpy`
for **15.1%**, and the Slint image-texture path for **13.5%**. The blend percentage
is nested inside the span percentage, not additional. These are user-CPU sample
shares, not independent wall timers or measurements of DRAM bandwidth.
Symbolization recovers inline frames, not full runtime call stacks; in
particular, `memcpy` samples cannot all be assigned to a particular caller.

A disposable release/LTO executable imported the production renderer and
linked the existing Yocto Clock/Slint libraries. It held Classic **08:08:00**
fixed, with events/date disabled, seed 7 and a 4:3 camera. Counts were gathered
in a separate instrumented executable, not in the timing/sampling executable
or production app. Counted and uncounted images had identical whole-frame
pixel hashes at both resolutions.

At 2×, one frame performs:

| Work | Pixel operations per frame |
| --- | ---: |
| Background initialization | 3,145,728 opaque writes |
| Remaining opaque geometry | 1,054,213 opaque writes |
| Digit glow (360 polygons) | 2,778,110 blends |
| Corner lamps | 1,061,269 blends |
| Frame shadows | 138,606 blends |
| **Total translucent work** | **3,977,985 blends** |

These are operations, not unique pixels: overlapping shapes count repeatedly.
The corresponding logical RGB reads/writes total about **36.5 MB/frame** before
Slint presentation; this is not a count of actual cache/DRAM transactions.
There are 46,428 blend spans, with 419,537 pixels (10.5% of blended pixels)
handled by the scalar short-span/tail path. At 1×, there are 1,019,202 blends;
17.9% are scalar tail pixels.

With the kiosk paused, three runs per configuration each warmed up 20 frames
and timed 150 frames. The middle repeat reversed variant order. Median per-run
mean raster time, excluding simulation, scene construction and display:

| Fixed-face diagnostic | 1× ms/frame | 2× ms/frame |
| --- | ---: | ---: |
| Full scene | 6.645 | 21.974 |
| Without digit glow | 3.517 | 12.637 |
| Without digit glow or lamps | 2.705 | 9.831 |
| Background only | 0.829 | 3.365 |

Thus, removing both lighting effects cuts this Pi raster workload by about
**55%**, not the 84% seen in the earlier workstation ablation. Do not transfer
one machine's percentage to another. These are deliberately altered diagnostic
images, not proposed appearance changes. A further 900-frame fixed-face CPU
sample collected 19,459 samples, zero lost: about **57.7%** in blending,
**19.1%** in `memcpy`, and **10.4%** in polygon scan conversion. Scalar blend
loop/channel source lines alone accounted for about **19.2%**. Source-line
attribution is approximate, not an instruction-latency or cache-miss profile.

A separate fill-only control rotated three buffers, matching the rasterizer's
working-set pattern, with 240 fills per run and three order-alternating runs:

| Fill control | Bytes written per frame | Median ms/frame |
| --- | ---: | ---: |
| Current 256-pixel RGB block fill | 9 MiB | 3.433 |
| Zero-fill (`memset`-style) | 9 MiB | 3.430 |
| Copy a complete RGB source buffer | 9 MiB | 4.265 |
| Scalar three-byte RGB slice fill | 9 MiB | 4.978 |
| Packed `u32` slice fill | 12 MiB | 4.555 |

The current large clear is already close to the zero-fill control. This points
to the cost of writing the full working set on this device, rather than an
especially bad clear loop. Simply switching to four-byte pixels is not an
established win: its larger clear was slower here, though blending and display
conversion would need separate measurements before judging the whole format.

The fixed runs started/ended at 72.1/74.0°C and 1.5 GHz with `ondemand` unchanged;
these are endpoint observations, not continuous throttle monitoring. The
existing Clock session was resumed after each paused batch, with no persisted
settings or production rendering changes. Raw reports, sampled addresses,
symbolization and diagnostic sources are retained under
`target/clock-benchmarks/raster-profile.Qk8S6Tit/`.

Next experiments should target the blend loops (including short/tail spans),
overlapping lighting work, and the separate presentation pass. Unchanged-frame
caching would still help idle power use, but is not an explanation or a fix for
the cost of rendering an actively changing frame.

## Live native-resolution comparison (2026-09-29)

The same deployed Pi 4 binary was tested at **1× → 2× → 1×**, then left at 1×.
The 1024×768 display uses a 1024×768 RGB scene buffer at 1×, versus 2048×1536 at
2×. The LinuxKMS RGB presentation path samples every second source row/column
at 2×; it does not average a 2×2 block into an antialiased output pixel. UI text
is rendered separately at display resolution.

Automatic events were temporarily set to Off. Each launch retained Classic,
12-hour time, date display, Heavy rain, seed 0 and the existing event toggles.
Four live idle snapshots were taken three seconds apart, followed by a manual
rain preview sampled at raining-phase ticks 600, 780, 960 and 1140. Screenshots
were taken after each measured phase, not during its timing windows. Medians
of the four snapshots per phase:

| Measurement | 1× first | 2× | 1× repeat |
| --- | ---: | ---: | ---: |
| Idle submitted FPS | 60.0 | 41.4 | 60.0 |
| Heavy Rain submitted FPS | 60.0 | 34.3 | 60.0 |
| Idle host preparation, ms/frame | 6.14 | 17.16 | 6.45 |
| Heavy Rain host preparation, ms/frame | 8.01 | 21.11 | 8.32 |
| Idle main-loop CPU / elapsed time | 72.8% | 99.0% | 74.4% |
| Heavy Rain main-loop CPU / elapsed time | 85.8% | 99.0% | 88.2% |

All phases retained about 60 UPS. KMS completed-flip rates corroborate the frame
counts: about 60.0 at 1×, and 41.6/34.3 for idle/rain at 2×. At 1×, idle frames
spend about 4.2–4.5 ms waiting for a display flip, versus essentially no wait
at 2×. CPU percentages describe the measured main-loop thread, not whole-device
CPU utilization. Native resolution restores frame-budget headroom here, but
does not make the renderer low-power during idle.

These are sequential live observations, not pixel-identical benchmarks: the
wall clock advanced from 9:34 through 9:36 PM, changing digit geometry and rain
surfaces. Use the fixed-face/headless comparisons above for controlled cost
comparisons. The governor remained `ondemand`; start-of-run frequencies were
1.1/1.5/1.3 GHz respectively, not a fixed-frequency experiment. Temperature
endpoints ranged from 67.7 to 70.6°C. Visual inspection of the native-size idle and rain captures found
no clipping/layout regressions; some fine outlines are slightly heavier at 1×.
No major visual benefit from 2× was apparent in these captures.

Demo mode and the other Clock preferences were restored. The 1× setting is
persisted, the Clock is unpaused, and the service did not restart. Manual test
launches also changed the launcher's last-selected scenario from NES to Clock;
autostart remains enabled for Clock. The first settings save took 24.1 seconds
(later scale-save observations were fast); that launch delay is excluded from
all rendering measurements and remains a separate observation.

Raw status/state snapshots, original/final settings, scripts and screenshots
are under `target/clock-benchmarks/scale-comparison.k3yaspF4/`. No new production
rendering code or device binary was deployed for this comparison.

## Native-resolution follow-up: short blends and covered clears (2026-09-29)

Keep 1× rendering. This follow-up makes two bounded changes, with no rectangle
fast path, polygon/lighting changes, extra image caches, or GPU implementation:

- After sixteen-pixel NEON batches, blend an optional eight-pixel batch before
  the scalar tail. Integer rounding, RGB layout and clipping remain identical.
- In LinuxKMS's existing RGB image path, defer a solid window-background clear.
  Discard it only if the first eligible opaque RGB image covers **every** dirty
  region pixel. Otherwise clear before any image write or fallback line access;
  finish a background-only frame by clearing before returning. This retains
  buffer-age policy, row padding, ordering and generic/rotated rendering. The
  pending color and bounded region live only within one render call.

The application scene-buffer clear is unchanged. This removes a different
clear: the Slint output buffer beneath an opaque image. In diagnostics,
`kms_background_*` now measures actual fills when they occur, potentially
inside a later item operation; `kms_core_background_*` measures the initial
callback, which can defer work. Neither should be added to its enclosing draw
timer. Zero background calls in full-image frames means the fill was omitted,
not that the profiler lost its timing.

### Fixed-workload Pi 4 comparisons

The same fixed Classic 08:08, seed-7 raster fixture used above, with twenty warm
frames and 150 measured frames per run, compared before/after in three paired
repeats (reverse order in repeat two). Median per-run mean raster wall times:

| Scale | Sixteen-pixel batches | Plus eight-pixel batches |
| --- | ---: | ---: |
| 1× | 6.506 ms | 6.090 ms |
| 2× diagnostic only | 20.659 ms | 19.622 ms |

The native fixture is about **6.4% faster**, on top of the earlier sixteen-pixel
improvement. Pixel hashes agree. The kiosk was paused, the governor remained
`ondemand`, and the endpoints were 1.5 GHz and 67.7–70.6°C; endpoints do not
establish continuous frequency or thermal behavior.

The backend's ignored `benchmark_opaque_rgb_presentation` test also ran on the
Pi with the old and new production buffer wrappers, in before/after/before/after
process order. Each process used four alternating generic/RGB blocks of 100
draws after ten warmups, at 1024×768. The fixed native-size image's RGB-path
median fell from **2.866 ms to 1.794 ms**. Background-only controls remained
about 1.01 ms; the unchanged generic native-image control was 5.56/5.68 ms.
These are frozen-image wall times in ordinary RAM, not mapped DRM memory,
complete application frames, or displayed FPS. Frequency was not held fixed.

### Live Picade 2 check

The installed Yocto release client changed from `dbab752d…` to
`0674730128a0351001f3d7df3542fe942ec0884a1f5638b88e27e2fc07b7d5f0`.
Before and after each used 1×, Classic, 12-hour time/date and Heavy Rain, with
automatic events temporarily Off. Four idle snapshots three seconds apart and
four raining-phase snapshots at ticks 600/780/960/1140 gave these medians:

| Measurement | Before | After |
| --- | ---: | ---: |
| Idle KMS presentation CPU | 5.589 ms | 4.559 ms |
| Heavy Rain KMS presentation CPU | 5.067 ms | 4.214 ms |
| Idle main-loop CPU / elapsed time | 74.4% | 68.6% |
| Heavy Rain main-loop CPU / elapsed time | 88.0% | 82.0% |
| Idle submitted FPS / UPS | 60 / 60 | 60 / 60 |
| Heavy Rain submitted FPS / UPS | 60 / 60 | 60 / 60 |

Completed KMS flip counts confirm about 60 displays/s in every phase. These are
sequential live scenes, not identical geometry: readings changed from 10:04 to
10:06–10:07 PM. Native raster preparation was about 6.46/6.52 ms idle and
8.36/8.34 ms raining; use the fixed fixture to isolate the blend improvement.
Both live captures began at 1.2 GHz, with temperature samples of 67.2–68.7°C.

Background fills disappear from full-image draws, but **do not claim the entire
old clear time as a net saving**: its approximately 2 ms is partly offset by a
slower following RGB blit (idle 2.10 → 3.30 ms, rain 1.83 → 2.91 ms). The net
presentation saving is about 0.85–1.03 ms. These measurements do not identify
the reason for the blit's increase; mapped-memory/cache effects and frequency
need controlled attribution before changing the copy implementation.

Validation: 464 client tests, 288 Clock tests, four headless benchmark tests and
six presentation integration tests passed. The backend's 23 non-benchmark tests
passed on both workstation and Pi, including new coverage/clear-call checks,
background-only screens, transparency, gradients, prior drawing, resizing,
padding, all rotations, partial/disjoint damage and one/two/three-buffer scene
transitions. Actual ARM blend tests passed, and all **540 complete Clock frames**
matched the original scalar renderer byte-for-byte across fonts, events and
resolutions. The ignored timing test remains opt-in with no timing assertion.
Formatting and diff checks pass. Strict standalone backend Clippy is blocked
by 31 warnings in unchanged vendor files; normal Clippy completes and reports
none in this follow-up's changed renderer code.

Idle, rain, launcher and Clock-settings captures were visually checked. Demo
mode was restored and the 1× Clock resumed; the saved settings are byte-for-byte
unchanged from before this follow-up. The service has zero crash restarts and
no reboot was needed. Only Picade 2 was updated in this follow-up. Reports,
collectors, source/build helpers and captures are retained locally in
`target/clock-benchmarks/render-tweaks.R0HfI1ay/`.

### Rotated HyperPixel compatibility check (2026-09-30)

The same release bundle (`0674730128a0351001f3d7df3542fe942ec0884a1f5638b88e27e2fc07b7d5f0`)
was subsequently fast-deployed to `spacewars.local`, without rebooting. This
Pi 5's existing 2× setting was preserved for the regression check: an 800×480
logical viewport, 1600×960 scene image and 480×800 physical output with rotation.
Clock, spinning marquee, rain, pause and Clock Controls captures were visually
checked, as was returning to the launcher and starting Clock again.

Live samples reported about 60 FPS/UPS and 2.85–2.90 ms KMS render CPU. This is
not a fixed-workload before/after performance comparison. As expected, the
rotated path used generic texture drawing (zero RGB fast blits) and retained
the background fill. The service remained active with zero crash restarts,
saved settings matched byte-for-byte, and Clock was left running with its
original Demo profile. Local captures and state are retained in
`target/clock-benchmarks/hyperpixel-smoke.lW3NDxT0/`.

## Fixed-workload benchmarks

```sh
cargo build --locked --release -p engine-client
./benchmark-clock.sh
```

The wrapper runs all seventeen cases at 1024×768, raster scales 1 and 2, three
independent processes per combination. Each run warms up for two simulated
seconds, resets the seeded scenario, then measures 15 simulated seconds.
Each CSV row represents exactly 60 fixed steps and 60 rendered/prepared frames,
run as quickly as possible, without sleeping. Total wall time depends on the
machine, viewport, renderer and workload. Longer runs can use `--seconds 60`.

Reports go into a new unique directory under `target/clock-benchmarks/`. It
contains raw per-run CSV, separate stderr logs, and a metadata file with UTC
collection time, system identity, binary SHA-256 and workload options. The
wrapper also captures temperature and CPU governor/frequency before and after
each run where Linux exposes them, and prints a small per-run timing summary.
No saved Clock settings or
launcher choices are changed. `--output DIR` selects another report parent;
failed runs retain their partial output and show the error log.

Rain baseline (local desktop, Rust 1.89 release, 1024×768 raster at scale 1,
seed 7, two warm-up seconds, 45 measured simulated seconds, three processes):
idle averaged 0.144 ms/frame; Heavy Rain averaged 0.246–0.247 ms/frame, including
construction, flotation, drainage and cleanup. Rain's simulation averaged
0.006 ms, scene generation 0.009 ms, and raster preparation 0.231–0.232 ms.
These are CPU-only samples collected while local validation was running, not
displayed FPS, a Pi measurement, or a CI timing threshold. Raw reports for this
run were retained locally under `target/clock-benchmarks/run.zhYlok3O/`.

```sh
# A smaller comparison; rerun for independent samples.
./benchmark-clock.sh --cases idle,digit-slide --repeats 3 --seconds 15

# CPU conversion only for vector; this does NOT draw the Slint scene.
./benchmark-clock.sh --renderer vector --scales 1 --repeats 3

# Fix the recipe explicitly, without borrowing the user's saved text/settings.
./benchmark-clock.sh --cases marquee --recipe text-ribbon

# The same fixture in Christmas, or turning between Christmas and Normal so
# that every frame but the first is in the middle of a fade (#462).
./benchmark-clock.sh --cases idle,rain --theme christmas
./benchmark-clock.sh --cases idle,rain --theme turning

# One Tanks fight a cycle, its contacts priced by contact charges. A cycle
# lasts as long as the longest fight can; seed 7's first fight at 4:3 is over
# in about 27 seconds.
./benchmark-clock.sh --cases tanks --seconds 30 --width 1024 --height 768

# Heavy rain, including duck entry, drainage and cleanup (42-second event).
# Short default runs sample the shower only; use 45+ seconds for the full cycle.
./benchmark-clock.sh --cases rain --seconds 45 --repeats 3

# Ceiling sunlight opening: beam, retained soil and paid grass growth. The hold
# lasts 365 seconds; 15-second runs sample the opening and a young patch, while
# 60+ seconds measure the established lawn under the beam.
./benchmark-clock.sh --cases idle,grass --seconds 60 --repeats 3

# Idle residents: the development arena fixture's two owners in the run's
# arena. They settle within three seconds, so 60-second runs measure them
# almost entirely at rest.
./benchmark-clock.sh --cases idle,residents --seconds 60 --repeats 3

# Crow visits: one crow, or a flock of four, the most a visit holds. The dry
# cases bring their crows as each 23-second cycle starts; the rain cases bring
# them 24 seconds into each 47-second cycle, once Heavy Rain's shower is over
# and its water lies pooled. 47-second runs cover one rain visit or two dry ones.
./benchmark-clock.sh --cases idle,crow,flock,rain,rain-crow,rain-flock \
  --seconds 47 --repeats 3

# A single raw run, without the wrapper.
target/release/engine-client --scenario clock --benchmark-headless --seed 7 \
  --clock-benchmark-case meltdown --renderer raster --raster-scale 2 \
  --benchmark-width 1024 --benchmark-height 768 \
  --benchmark-warmup-seconds 2 --benchmark-seconds 30 \
  --benchmark-report /tmp/clock-meltdown.csv
```

Fixtures ignore wall time, physical input, and saved Clock settings. They show
24-hour **08:08**, refresh the seconds/colon once per simulated second, and use
the fixed seed. `idle` stays anchored, and so does `residents`, which starts
with the development arena fixture's two owners: five balls dropped onto the
closed floor of the run's arena, which steps every tick (see [Sharing the run's
physics arena](clock.md#sharing-the-runs-physics-arena)). Each other case
previews its named event, including construction, active phases, cleanup, the
normal two-second cooldown, and one second of idle before repeating. Digit Slide
intentionally rolls all four digits as a dense preview; ordinary minute changes
usually move fewer.
Marquee uses the specified recipe and the fixed default `SPACE WARS` message.
Its 15-second cycle is the longest; use at least 15 seconds to cover every phase.
`crow` and `flock` preview no event and `rain-crow` and `rain-flock` preview
Heavy Rain; each brings its crows with `ClockState::preview_crows`. From ten
seconds into each visit until its 22-second cap the face reads **11:11**, so
the crows' perches change under them, as when the minute turns.
Fixtures wear Normal unless `--theme` chooses `christmas`, or `turning`, which
changes between Christmas and Normal through the settings, as the live controls
do, each change as the last half-second fade ends. Every theme runs the same
scene, tick for tick. The live fixture takes the same choice, as in
`spacewars-cli host clock-benchmark rain --theme christmas`.

Warm-up exercises the real renderer, retaining its buffers/caches; the scenario
is reconstructed with the same seed before measurement, so warm-up length does
not change which simulation ticks are measured. Physics/event creation is still
included in the first measured cycle. For steady-state comparisons, collect
multiple complete cycles and repeats, and report cold-start effects separately.

CSV **benchmark version 2** added metadata/resource columns to the existing
host report, and **version 3** adds `clock_theme` after `clock_recipe`.
**Version 4** adds `spacewars_case` after `clock_theme`, and `avg_capture_ms`,
`avg_contact_bind_ms` and `avg_contact_price_ms` after `avg_rapier_ccd_ms`.
Consume columns by name, not numeric position:

- `viewport_width/height` are logical pixels; `internal_width/height` are the
  actual raster allocation dimensions (rounded up). Scale 2 means **four times
  as many pixels**: 1024×768 becomes 2048×1536.
- `avg_step_ms` includes scripted actions and simulation. `avg_render_ms` is
  draw-list generation. `avg_present_ms` is CPU rasterization/image creation or
  vector scene conversion—not Slint drawing, GPU upload, composition or vsync.
- `avg_raster_clear_ms` measures frame background initialization. When a single
  frame starts with an opaque, unstroked rectangle covering every pixel, the
  renderer paints that color directly and skips the redundant primitive.
  `avg_raster_other_frames_ms` then covers the remaining Clock drawing. Compare
  their sum as well as the individual stages across this optimization; work
  was both accelerated and removed, not just moved between timing buckets.
- `avg_total_ms` and total percentiles cover the same whole-frame CPU interval,
  including bookkeeping. Output/file I/O is outside that interval.
- `max_scene_items` is the peak prepared scene item/primitive count in the row
  (renderer-dependent); `max_bodies/max_colliders` report Clock physics peaks.
- `event_active_frames` distinguishes active-effect rows from cooldown/idle
  rows. Whole-cycle averages deliberately include recovery/idle work; do not
  mistake them for active-phase-only costs.
- Percentiles describe each 60-frame row. The wrapper reports the worst row's
  p95, not a whole-run p95. Compare median **per-run means** across repeats;
  averaging p95 values does not produce a combined percentile. The client's
  standard error ends with the whole run's step and frame p50, p95, p99,
  p99.9 and max, which the wrapper keeps in each run's log.
- For Clock, the physics columns (`avg_physics_ms` and the `avg_rapier_*`
  stages) are the run's arena step, which is zero on a tick without one.
  Clock's other work has no timers. `avg_capture_ms` is contact capture
  within that step, and `avg_contact_bind_ms` and `avg_contact_price_ms` are a
  Tanks fight's contact charges: binding the tanks and terrain before each
  step, and pricing the step's impacts after it.

Clock currently exposes these fixtures headlessly only. Its normal launcher,
pause menu, local-time source and Preview controls are unchanged; `host benchmark`
and the B shortcut remain unavailable for Clock. Pizza and Spacewars retain
both visual and headless benchmarks and gain the shared viewport/warm-up metadata.

## Ceiling sunlight opening (2026-10-19)

The `grass` fixture requests Grass once at tick 0, so a 60-second window covers
the five-second opening, soil arrival and paid growth to the 64-tissue patch
under the beam; the ceiling refuses the fixture's later repeat requests. Pi 4
`sw-picade-2` (Raspberry Pi 4 Model B Rev 1.2, Linux 6.6.63-v8, ondemand
governor, about 64 °C, kiosk parked at its launcher), release `pi-kiosk-gpu`
client `9fd416de…` built from `c557d47` plus this fixture with the Yocto SDK,
headless 1024×768 raster, seed 7, two warm-up seconds, 60 measured seconds,
three processes per combination. Values are medians of per-run means; p95 is
the worst row of any run:

| Case | Scale | Step ms | Scene ms | Prepare ms | Total ms/frame | Worst row p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| idle | 1 | 0.007 | 0.141 | 6.857 | 7.010 | 7.934 |
| duck | 1 | 0.123 | 0.150 | 7.087 | 7.360 | 8.744 |
| grass | 1 | 0.298 | 0.367 | 7.370 | 8.041 | 9.452 |
| idle | 2 | 0.009 | 0.150 | 21.703 | 21.868 | 24.889 |
| duck | 2 | 0.121 | 0.152 | 22.127 | 22.401 | 25.239 |
| grass | 2 | 0.302 | 0.369 | 22.793 | 23.470 | 26.620 |

At the production 1× scale the opening adds about 1.0 ms per frame over idle:
0.29 ms of simulation (retained soil and one-second biology), 0.23 ms of scene
generation (silhouettes, the light query and the beam envelope) and 0.5 ms of
raster preparation for the translucent beam and opening. That is roughly 6% of
the 16.7 ms frame budget, and the worst p95 row stays under 10 ms. At 2× the
same work adds 1.6 ms to a frame that is already above the budget when idle,
matching the earlier idle 2× observation. These are CPU-only headless samples,
not displayed FPS; raw reports are retained under
`target/clock-benchmarks/run.lSUiHORH/`. The same cases were re-measured on the
final build on 2026-11-02, with live samples: see
[Ceiling sunlight opening on the Picade](#ceiling-sunlight-opening-on-the-picade-2026-11-02).

## Idle arena residents (2026-10-31)

The `residents` fixture is `idle` with the development arena fixture's two
owners in the run's arena: five balls dropped onto the closed floor as the run
starts, all asleep within three seconds, in an arena that steps every tick while
nothing else happens. It measures what idle residents cost: that step, the floor
the arena keeps under them and five filled circles.

Pi 4 `sw-picade-2` (Raspberry Pi 4 Model B Rev 1.2, Linux 6.6.63-v8, ondemand
governor, 57–64 °C), release `pi-kiosk-gpu` client `8dfb6e4b…`, built by the
Yocto recipe with Rust 1.94 from a clean `6eb6bddc` and run from `/tmp`,
headless 1024×768 raster, seed 7, two warm-up seconds, 60 measured seconds.
Three invocations of the wrapper ran one process per case and scale, the second
in the opposite case order, with the kiosk on its App Settings page. Values are
medians of per-run means; p95 is the worst row of any run:

| Case | Scale | Step ms | Scene ms | Prepare ms | Total ms/frame | Worst row p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| idle | 1 | 0.011 | 0.140 | 6.300 | 6.458 | 7.130 |
| residents | 1 | 0.064 | 0.136 | 6.315 | 6.520 | 7.217 |
| idle | 2 | 0.011 | 0.140 | 19.451 | 19.609 | 21.550 |
| residents | 2 | 0.063 | 0.137 | 19.404 | 19.609 | 21.308 |

Residents add about 0.05 ms of simulation per frame at either scale, which is
the arena's step with every ball asleep: 0.3% of the 16.7 ms frame budget.
While the balls drop, in the first three seconds, the step takes about 0.1 ms.
Drawing them costs nothing measurable: raster preparation differs from idle's
by less than it varies between runs, and scene generation is a few microseconds
lower, not higher. The arena holds 6 bodies and 6 colliders throughout, the
five balls and the floor kept under them, and no event runs. Raw reports are
retained under `target/clock-benchmarks/picade-residents-20261031/`.

A first run, with the kiosk returned to its launcher, measured a similar step
cost of 0.06 ms. But the launcher's Auto-start had started Clock again 10 s
after it was shown, before that run began, so a live Clock shared the device
throughout and moved preparation at 2× by up to 0.35 ms between the cases. On
App Settings, which suspends Auto-start, the kiosk took about a fifth of one
core, against a third for a live Clock and half for a paused one. That run's
reports are kept beside the others in `with-live-clock.run.E6LboJvA/`.

The workstation (AMD Ryzen 7 9800X3D, Linux 7.0.0-38-generic, powersave
governor) ran release client `5e3ad018…`, built with Rust 1.89 from `0f0b3dc8`,
with three processes per combination in case order:

| Case | Scale | Step ms | Scene ms | Prepare ms | Total ms/frame | Worst row p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| idle | 1 | 0.000 | 0.010 | 1.668 | 1.678 | 2.743 |
| residents | 1 | 0.002 | 0.011 | 1.670 | 1.683 | 1.962 |
| idle | 2 | 0.000 | 0.011 | 5.353 | 5.364 | 6.068 |
| residents | 2 | 0.002 | 0.011 | 5.353 | 5.365 | 5.770 |

There residents add about 2 µs of simulation per frame and under 1 µs of scene
generation. Raster preparation differs by no more than it varies between runs,
and so do the worst p95 rows. Leaving out the first three seconds changes no
median by more than 1 µs. These are CPU-only headless samples, not displayed
FPS; raw reports are retained under `target/clock-benchmarks/run.Oa2hOXuL/`.

## Ceiling sunlight opening on the Picade (2026-11-02)

The qualification half of #518, on the final build of the sunlight opening and
the moss succession: the headless table re-measured, then the opening sampled
live on the cabinet at raster scales 1 and 2 through opening, a mature patch, a
Duck crossing, closing and the aftermath.

**Build and device.** Source `2ffbc9ab` (`main` after #574; the tree is the one
`8e7a9ed3` built), built by the Yocto recipe for `raspberrypi-spacewars`
(release, aarch64, `pi-kiosk-gpu`; `engine-client` SHA-256
`d49ae20519ab58df20781b284b6244ad7d9a7eecc3bf3beec3245d45d287075c`,
compatibility `cbf51bf0…`), on `sw-picade`: Raspberry Pi 4 Model B Rev 1.4,
Linux `6.6.63-v8`, ondemand governor, HDMI 1024×768 at 60 Hz, FemtoVG on V3D
4.2.14.0 with Mesa 25.1.6, renderer preference `raster`. The fast updater
refused the cabinet's installed runtime (`de3ca81f…`, an image from
`e150c7a6`, before the OS manager's development installs), so nothing was
installed: the bundle's client and CLI ran from tmpfs under the kiosk unit
through a runtime drop-in with a copy of the cabinet's settings (24-hour,
Classic, its twelve saved event switches on; Auto-start off and automatic
events Off in the copy, and raster scale 2 for the second live run), and the
kiosk was returned to its installed client afterwards with its settings file
byte-for-byte unchanged.

**Headless fixtures.** `benchmark-clock.sh --cases idle,duck,grass --seconds 60
--repeats 3` from `/tmp`, with the trial kiosk parked at its launcher and no
Auto-start: seed 7, two warm-up seconds, 60 measured seconds, three processes
per combination, 67–74 °C at 1.0–1.5 GHz. Values are medians of per-run means;
p95 is the worst row of any run:

| Case | Scale | Step ms | Scene ms | Prepare ms | Total ms/frame | Worst row p95 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| idle | 1 | 0.071 | 0.123 | 6.746 | 6.947 | 7.746 |
| duck | 1 | 0.171 | 0.140 | 6.827 | 7.144 | 8.006 |
| grass | 1 | 0.777 | 0.488 | 7.196 | 8.467 | 9.594 |
| idle | 2 | 0.069 | 0.119 | 20.769 | 20.963 | 23.395 |
| duck | 2 | 0.167 | 0.137 | 21.129 | 21.438 | 23.075 |
| grass | 2 | 0.778 | 0.492 | 22.399 | 23.673 | 27.106 |

Against the [2026-10-19 table](#ceiling-sunlight-opening-2026-10-19), idle and
duck are 0.1–0.2 ms a frame cheaper at 1× and about 0.9 ms cheaper at 2×, but
the opening's whole-window cost over idle at 1× has grown from 1.0 ms to
1.5 ms: 0.71 ms of simulation, 0.37 ms of scene generation and 0.45 ms of
raster preparation, about 9% of the 16.7 ms budget, with the worst p95 row
under 10 ms. At 2× it adds 2.7 ms to a frame that is already 21 ms when idle.
The growth is in the simulation and scene stages, and it follows the patch:
per-second rows put the step at 0.06 ms before the delivery, 0.22 ms at six
seconds, 0.54 ms at twenty, 0.90 ms at thirty and 1.13 ms from 45 s on with the
full 64-tissue patch, while scene generation rises from 0.35 ms during the
opening to 0.50 ms with the lawn. The fixture's floor now carries the inset
layer of #559, 960 retained cells under the whole floor, and the arena of #568
steps every tick, neither of which the October table had; this record does not
attribute the growth further.

**Live sequence at scale 1, the cabinet's production profile.** Clock was
started from the launcher and settled for half a minute, then the CLI sampled
`status` and `clock state --json` every 3.3 s from four idle windows before the
request until 557 s after `clock trigger grass`, with `clock trigger duck` at
201 s and a 240-loop `host render-trace` in each phase (167 windows of 120
callbacks; the five windows that followed a screenshot are excluded). The event
seed put one opening at the far left of the face, seven soil columns wide
(about 24 of the 1024 pixels), and the patch grew to 28 tissues with 7 shoots
by 31 s, all 7 mature by 121 s. Every window reported 60 FPS and 60 UPS with
one update per callback, and every trace completed 240 flips in 240 loops at
60.005 Hz with no refresh skipped: interval p95 16.667–16.668 ms and maximum
16.671–16.694 ms, in the idle, opening, mature, Duck, closing, aftermath and
late-aftermath traces alike. Medians per phase, with the worst window's p95 in
parentheses (ms; CPU is the overlay's main-loop share):

| Phase (windows) | Interval | Step | Scene | Prepare | Callback | Primitives | KMS loop CPU | CPU |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Idle before the request (4) | 16.66 (16.84) | 0.059 | 0.222 | 0.232 | 0.596 (0.795) | 454 | 4.54 (6.02) | 28% |
| Opening, 0–3 s (2) | 16.67 (16.85) | 0.064 | 0.360 | 0.240 | 0.747 (1.195) | 472 | 4.85 (6.31) | 30% |
| Open, patch growing, 12–177 s (53) | 16.66 (16.88) | 0.710 | 0.675 | 0.248 | 1.733 (3.064) | 470 | 5.74 (8.57) | 35% |
| Open, mature patch, 180–195 s (4) | 16.67 (16.84) | 0.720 | 0.692 | 0.252 | 1.764 (2.406) | 474 | 5.81 (7.47) | 36% |
| Duck crossing, 216–222 s (2) | 16.67 (16.82) | 0.869 | 0.762 | 0.278 | 2.024 (2.667) | 547 | 6.16 (7.71) | 38% |
| Open after the Duck, 201–303 s (27) | 16.66 (16.87) | 0.731 | 0.695 | 0.252 | 1.777 (2.710) | 484 | 5.82 (7.73) | 36% |
| Closing, 306–362 s (16) | 16.66 (16.87) | 0.724 | 0.667 | 0.243 | 1.750 (2.714) | 448 | 5.67 (7.87) | 35% |
| Closed, first minute, 365–418 s (18) | 16.66 (16.85) | 0.724 | 0.259 | 0.249 | 1.332 (2.431) | 493 | 5.37 (7.42) | 33% |
| Closed, patch declining, 421–557 s (40) | 16.66 (16.89) | 0.688 | 0.257 | 0.244 | 1.298 (2.005) | 490 | 5.35 (7.14) | 33% |

With the patch under the beam the host callback costs 1.76 ms against 0.60 ms
idle, 7% of the refresh period, and the presentation loop's CPU 5.8 ms against
4.5 ms, another 8%; the overlay's main-loop share rises from 28% to 36%. By
stage: simulation +0.66 ms, which is the retained layer and the biology and
which stays at +0.63–0.67 ms after the ceiling closes; scene generation
+0.47 ms while the beam is up, the silhouettes, the light query and the beam
envelope, falling to +0.04 ms once the ceiling is closed; raster preparation
+0.02 ms, because at 1× the kiosk draws direct geometry on the GPU
(`gpu_scene_applied=true`, retained-culled) rather than rasterising on the CPU,
which is why the headless table's 7 ms of preparation does not appear here; and
+1.3 ms in the presentation loop while open, of which about 0.4 ms goes with
the beam and the rest stays with the layer and the blades. The largest callback
in any window was 4.5 ms, and a single host interval of 33.5 ms occurred at
269 s, the window in which three blades matured, with the flip cadence
unaffected (119 flips in 1982 ms). No capacity was reached: `optical_refusals`
stayed 0, the patch's seven shoots used 7 of the 64 receivers and the largest
scene was the Duck's 556 primitives.

The Duck, previewed at 201 s with the patch mature, opened its doors through
the retained layer (96 of 960 cells exported), ran the course and exited at
about 224 s with all three obstacles cleared, six to seven arena bodies in
flight. The crossing cost 0.26 ms more per callback than the open hold and held
60 Hz; its trace, started five seconds after the request, completed 240 of 240
flips with a 16.678 ms maximum. It also cost the patch: the tissue count dipped
from 28 to 23 and every mature blade lost its maturity, the patch regrew to 28
within six seconds, and the blades began maturing again at 269 s and were all
mature by 300 s. Closing began at 305 s; the first stressed tissue appeared at
318 s, 11 were stressed when the ceiling closed at 365 s and 24 by 380 s, the
first tissue was lost at about 480 s, and 4 living tissues with no shoots
remained at 539 s.

| Open with the mature patch at 195 s, the beam at the far left | The Duck crossing at 216 s |
| --- | --- |
| ![The 24-hour Classic face on the Picade at 60 FPS, with the seven blades of the lit patch at the foot of the far-left corridor](screenshots/clock/picade-ceiling-mature-device.png) | ![The Duck running the course across the opened floor under the face](screenshots/clock/picade-ceiling-duck-device.png) |

**No mat formed.** `moss_tissues` stayed 0 from the closing boundary to the end
of the run, 192 s later, where the reference sequence has 2 cells at 365 s and
18 by 545 s. The cause is the admission rule, reproduced headlessly with the
cabinet's launch seed at the 4:3 aspect: the boundary tries one placement per
opening, in the first soil column of its lit span, and the runtime refused it
for space because a living shoot stood in that column, as one did in all seven
columns of this span. Nothing retries later. Twelve further probe seeds at 4:3
ended the same way eight times, against once at the 5:3 reference aspect, whose
spans run to sixteen columns where the Picade's run from three to twelve. The
[sunlight doc](clock-ceiling.md#moss-succession-on-the-retained-floor) describes
the placement rule that replaced it: the nearest free column beside the span.

**Live sequence at scale 2.** The same sequence, after restarting the trial
kiosk with `raster_scale = 2.0`. At 2× the direct-geometry GPU scene is not
applied, since it is a 1× path, so the client rasterises 2048×1536 on the CPU
(clear 3.6 ms, drawing 14.1 ms, image 5.0 ms) and uploads 12.6 MB a frame. That
is over budget before any event: idle windows reported 30.6 FPS at 60 UPS with
two updates per callback, 22.8 ms of preparation and 100% main-loop CPU, and
the idle trace ran at 29.3 Hz with 182 refreshes passed without a flip in 175
loops. The opening took the kiosk from 30.6 to 27.3–28.9 FPS, UPS held at 60
throughout, and every traced phase ran at 27.3–28.3 Hz with interval p95 at
50 ms, every second or third refresh; 65–71 °C. Medians per phase, with the
worst window's p95 in parentheses (ms; step is per callback, at 2.1 updates
each):

| Phase (windows) | FPS / UPS | Interval | Step | Scene | Prepare | Callback | KMS loop CPU |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Idle before the request (4) | 30.6 / 59.8 | 32.75 (36.22) | 0.064 | 0.162 | 22.780 | 23.081 (24.301) | 32.58 (36.11) |
| Opening, 0–3 s (2) | 28.9 / 59.4 | 34.43 (36.34) | 0.074 | 0.252 | 24.288 | 24.692 (26.191) | 34.32 (36.34) |
| Open, patch growing, 12–179 s (54) | 27.9 / 60.0 | 35.95 (40.42) | 0.937 | 0.526 | 24.897 | 26.342 (28.919) | 35.83 (40.22) |
| Open, mature patch, 182–197 s (4) | 28.2 / 59.7 | 35.51 (38.25) | 0.935 | 0.497 | 24.389 | 25.907 (27.238) | 35.34 (37.64) |
| Duck crossing, 215–221 s (3) | 27.7 / 60.1 | 36.08 (38.84) | 1.178 | 0.553 | 24.532 | 26.387 (27.854) | 35.80 (38.25) |
| Open after the Duck, 201–303 s (27) | 27.3 / 60.0 | 36.70 (40.37) | 0.983 | 0.530 | 25.491 | 27.084 (28.912) | 36.53 (40.29) |
| Closing, 307–363 s (17) | 27.3 / 60.3 | 36.59 (39.94) | 0.972 | 0.524 | 25.389 | 26.967 (28.760) | 36.45 (39.97) |
| Closed, first minute, 366–419 s (18) | 28.4 / 60.0 | 35.31 (38.83) | 0.929 | 0.204 | 24.457 | 25.681 (27.651) | 35.13 (38.36) |
| Closed, patch declining, 422–557 s (40) | 27.6 / 60.0 | 35.94 (40.31) | 0.918 | 0.211 | 25.001 | 26.227 (29.086) | 35.75 (39.37) |

So the production profile, 1×, holds 60 Hz through the whole sequence, with
about 15% of the refresh period spent on the opening with its mature patch and
18% while the Duck crosses it, and no tuning limit is needed on this device for
the beam, the silhouettes or the biology. The 2× shortfall is the CPU raster
path's, present before the opening and 3–4 ms a frame worse with it; its
mitigation is the cabinet's own setting, 1×, which the GPU scene path serves.
Raw reports, samples, traces, captures, the sampling script and the headless
probe are retained under `target/clock-benchmarks/picade-ceiling-20261102/`.

## Live CPU timings

```sh
spacewars-cli status
ssh spacewars@picade.local spacewars-cli status
```

For ordinary frame-based scenarios, the host now records a bounded rolling
window of at most **120 unpaused callbacks**. `host_*_avg_ms`, `host_*_p95_ms`
and `host_*_max_ms` expose:

- `interval`: elapsed time between host callbacks, including event-loop waits;
- `step`: input/control handling and simulation for that callback;
- `scene`: draw-list generation, counts and pointer projection setup;
- `prepare`: CPU raster/vector preparation and setting Slint properties;
- `callback`: total measured host callback work, including diagnostics/UI work.

The existing `fps` counts host callbacks, not verified display scanouts.
`host_updates_per_callback` makes catch-up visible. A low callback rate with
small `callback` cost points to work/waits **outside** the measured callback;
it does not by itself identify GPU, Slint, vsync or timer scheduling as the cause.
Native/realtime NES has its own telemetry and is not covered by these CPU stages.

Samples reset on scenario replacement, pause/resume and viewport/internal-size
changes. Publishing is at the existing roughly one-second cadence and uses
already completed callbacks; it does not instrument Slint's renderer. The window
can contain several Clock phases, so use fixed headless cases for per-event
comparisons. Time values are observations, never unit-test thresholds.

## Picade procedure

Use the Pi 4 `picade.local`, not another checkout's Pi 5 target. Deploy a matching
client with the usual updater, then return the kiosk to its launcher before
running headless tests so an active scenario does not compete for CPU/memory
bandwidth. When the updater refuses the cabinet's installed runtime, the bundle
can run from tmpfs under the kiosk unit for the measurement instead, as the
[2026-11-02 record](#ceiling-sunlight-opening-on-the-picade-2026-11-02)
describes. With [Auto-start](auto-start.md) on, the root launcher starts its
activity again after the idle delay, so open App Settings from the launcher,
which suspends it. Avoid screenshots during measured runs. Keep cooling, CPU
governor, power supply, display mode and background load comparable; collect
multiple runs and note throttling/temperature when investigating device results.

```sh
scp benchmark-clock.sh spacewars@picade.local:/tmp/benchmark-clock.sh
ssh spacewars@picade.local \
  'bash /tmp/benchmark-clock.sh --client /usr/bin/engine-client --output /tmp/clock-benchmarks'
# Copy the printed report directory back to the workstation for comparison.
```

After headless runs, launch normal Clock and sample `status` under identical
event/profile settings at scales 1 and 2. This measures the real UI separately
from the headless CPU ceiling. Restore the player's original settings afterward.
No performance optimization or quality-default change is implied by this harness.

## Initial Picade baseline (2026-09-10)

Pi 4, aarch64 Linux 6.6.63-v8, release Yocto binary, 1024×768 display. Client
SHA-256: `93a854eb7bcb23be56ae9e64bda001e8a4e97840f25f7dccfbd54f5f7acbc77c`.
The default matrix above collected 42 runs: seed 7, fixed 08:08, Clock Wave,
15 measured simulated seconds plus two warm-up seconds, three processes per
case/scale. The kiosk remained at its launcher during these headless runs.

These are **median per-run mean CPU milliseconds per frame**, including idle
and recovery phases—not displayed frame rates or active-phase percentiles:

| Fixture | Raster scale 1 | Raster scale 2 |
| --- | ---: | ---: |
| Idle | 3.575 | 11.969 |
| Falling | 3.950 | 12.853 |
| Color Cycle | 3.574 | 12.137 |
| Meltdown | 3.706 | 12.600 |
| Duck | 4.087 | 13.538 |
| Marquee (Clock Wave) | 3.693 | 12.228 |
| Digit Slide (all four digits) | 3.666 | 12.326 |

Raster preparation dominates this workload. For idle scale 2, about 4.66 ms
goes into clearing the pixel buffer and 7.25 ms into drawing Clock's frame;
scenario stepping takes about 0.004 ms. Falling's whole-cycle simulation cost
is about 0.23–0.25 ms/frame. These figures suggest examining repeated raster
work before simplifying Clock's simulation or effects.

The `ondemand` governor was unchanged. Per-run endpoint temperatures ranged
from 72.1°C to 79.4°C (initial metadata: 71.6°C); frequency snapshots ranged
from 0.9 to 1.5 GHz. These are endpoint observations, not continuous monitoring
or proof that throttling never occurred. Cases ran in the listed order with
scale 1 before scale 2, so thermal/order effects are not fully controlled.
Treat small differences between effects cautiously, and use cooler, reordered
repeats when evaluating small optimizations. This is an initial baseline, not
evidence of a regression against an earlier build.

Normal on-screen Clock was then sampled separately with profile **Off**, at
the current local time, with 103 scene primitives. Each scale had ten status
samples one second apart after the 120-callback window filled:

| Scale | Host callbacks/sec (range) | Mean callback interval | Mean callback CPU work | Mean CPU preparation |
| --- | ---: | ---: | ---: | ---: |
| 1 | 56.0–56.8 | 17.71 ms | 3.22 ms | 3.12 ms |
| 2 | 36.9–37.1 | 27.07 ms | 12.11 ms | 12.01 ms |

The means here summarize overlapping rolling windows, not independent runs.
Both maintained approximately 60 simulation updates/sec. Roughly 14–15 ms
between callbacks is outside the measured callback at either scale; the data
does not distinguish Slint/display work from timer or event-loop waits.
Reducing CPU raster work should help, but this alone does not establish the
cause of every missed display frame. Scale 2, Demo, all effect toggles and the
original 5% sound volume were restored after sampling.

Raw CSV, environment snapshots and live samples from this run are retained in
the collecting checkout's ignored
`target/clock-benchmarks/picade-20260910-TBMpiYaD/`. Future runs should keep their
own report directories and binary hashes rather than overwriting this baseline.

## Bulk RGB fills and background folding (2026-09-10)

The raster renderer now copies a 256-pixel repeating RGB block for large fills,
while keeping ordinary slice filling for short spans. This avoids the scalar
byte/halfword stores emitted for three-byte RGB slice fills in the release
desktop and ARM binaries. It retains the opaque RGB image format, reusable
buffers, existing alpha rules, rendering cadence and raster-scale defaults.
For a provably covering first rectangle, background initialization also replaces
the previously separate clear and background polygon paint. Other frames keep
the general clear-then-draw path; this is not Clock-specific rendering logic.

A fresh before/after comparison used the same Picade, 1024×768 logical viewport,
scales 1 and 2, all seven cases, three independent processes each, seed 7,
two-second warm-up and 15 measured simulated seconds. The kiosk stayed at its
launcher during both headless matrices. Both are optimized Yocto release builds:

- Before: `93a854eb7bcb23be56ae9e64bda001e8a4e97840f25f7dccfbd54f5f7acbc77c`
- After: `384050cdbca42776ee4c0d2407e1f4a71886dbe732669e6e3c241434b0ddff47`

Median per-run mean CPU milliseconds per frame at **scale 2**:

| Fixture | Before | After |
| --- | ---: | ---: |
| Idle | 12.382 | 5.374 |
| Falling | 13.066 | 6.231 |
| Color Cycle | 11.997 | 5.369 |
| Meltdown | 12.819 | 5.872 |
| Duck | 13.366 | 6.371 |
| Marquee (Clock Wave) | 12.221 | 5.383 |
| Digit Slide | 12.328 | 5.455 |

Idle's stage breakdown (medians calculated independently, so rounded rows do
not necessarily sum exactly to the whole-frame median):

| CPU stage | Before | After |
| --- | ---: | ---: |
| Clear / background initialization | 4.779 | 3.058 |
| Remaining Clock raster drawing | 7.535 | 2.251 |
| Draw-list generation | 0.046 | 0.043 |
| Scenario step | 0.004 | 0.004 |
| Image handle creation | 0.001 | 0.001 |

Thus the main gain is faster filling **and removal of an entire background
paint**, not an eightfold whole-renderer speedup. Idle scale 1 fell from 3.672 to
1.545 ms. The comparable desktop release idle scale-2 workload fell from 1.575
to 0.344 ms; rerunning the original desktop binary afterward measured 1.567 ms.
These remain CPU-only benchmarks, not displayed FPS.

Repeating the original Pi binary after the new matrix measured 12.145 ms for
idle scale 2 (three runs), versus the initial 12.382 ms. That small shift does
not explain the drop to 5.374 ms. These confirmation reports are in
`target/clock-benchmarks/fills-picade/before-check/`.

A separate Pi fill probe, cycling three 9 MiB buffers with changing RGB colors,
measured approximately 4.64 ms for slice fill and 2.88 ms for the chosen bulk
copy. Block sizes from 64 to 4096 pixels and fixed-size copy loops all clustered
around 2.86–2.90 ms; copying by repeatedly doubling the initialized prefix took
4.32 ms. This suggests buffer writes/memory traffic deserve attention beyond
loop sizing, but it is not a measurement of the Pi's peak memory bandwidth.
Short spans have different tradeoffs and still leave room for improvement.

The governor remained `ondemand`. Before endpoint temperatures were
77.4–80.3°C; after endpoints were 72.1–79.4°C, with frequency snapshots spanning
0.9–1.5 GHz in both matrices. These are not continuously controlled thermal or
clock measurements. Keep that caveat for small differences between fixtures.

Live Clock was also measured at scale 2, profile **Off**, 103 primitives, after
the 120-callback timing window filled (ten samples one second apart):

| Live metric | Before | After |
| --- | ---: | ---: |
| Host callbacks/sec | 37.55 | 45.51 |
| Mean callback interval | 26.61 ms | 22.01 ms |
| Mean measured callback work | 11.96 ms | 4.95 ms |
| Mean CPU preparation | 11.85 ms | 4.86 ms |
| Process/service CPU, fraction of one core | 99.2% | 99.1% |

The live samples use local wall time, not identical frozen clock digits, and
summarize overlapping rolling windows. CPU utilization comes from service CPU
nanoseconds divided by elapsed `/proc/uptime` over each sampling interval.
Host callback rate is not a scanout measurement. The approximately 17 ms now
outside the measured callback includes the Slint/display/event-loop path, but
is **not** a directly instrumented Slint rendering duration. The Pi uses
`linuxkms-software`; that remaining work needs direct profiling before choosing
the next presentation optimization. The renderer speedup has improved live
throughput, but has not yet reduced total CPU utilization at this setting.
Demo and the original event, message, scale and sound settings were restored.

Raw matrices are retained in the collecting checkout under
`target/clock-benchmarks/fills-picade/{before,after}/`, with matching desktop
reports under `fills-desktop-before/`, `fills-desktop-after/`, and
`fills-desktop-before-check/`. Each run directory includes the binary hash,
per-run environment observations and original CSV stage timings.
The same Picade directory retains `live-before.txt`, `live-after.txt`, and the
isolated fill probe source/results; screenshots were taken outside timed runs.

## Live LinuxKMS presentation profiling

The Pi software backend adds bounded `kms_*` fields to the existing status
response. Query it on a running kiosk, not in the headless benchmark:

```sh
ssh spacewars@picade.local 'spacewars-cli status'
```

These measurements cover work outside the host timer callback. They retain the
last **120 completed event-loop iterations**, which are not necessarily 120
draws or timer callbacks. The current in-flight iteration is excluded. Counters
are also available as lifetime totals. No per-frame output or filesystem writes
are performed; percentile sorting and text formatting happen only on a status
request. Set `SPACEWARS_KMS_PROFILE=0` before application startup to disable the
clocks and recording. Other backends do not publish these fields.

| Stage | Scope |
| --- | --- |
| `loop` | Whole event-loop iteration, including blocking waits |
| `timers` | Slint timer/animation updates, including the host's existing callback |
| `callbacks` | Queued event-loop callbacks, including IPC/status requests |
| `render` | Render-if-needed and presentation, inclusive of the stages below |
| `map` / `unmap` | Mapping/unmapping the DRM backbuffer |
| `draw` | Slint software rendering into the selected direct or RAM buffer |
| `draw_generic` / `draw_rgb` | Whole draw classified by selected texture implementation, **included in `draw`** |
| `background` | Solid window-background fill, **included in `draw`** |
| `rgb_blit` | Eligible opaque RGB texture drawing, **included in `draw`** |
| `copy` | Copying a completed RAM frame into the mapped display buffer, if enabled |
| `flip_wait` | Waiting for the previous DRM page-flip event |
| `submit` | Buffer rotation/bookkeeping and the DRM submission call |
| `dispatch` | Event dispatch, input handling and blocking poll wait |

Each stage exposes wall and **UI-thread CPU** total, mean, p95 and maximum
milliseconds. Wall time includes descheduling and waits; CPU time does not.
Statistics are per iteration in which that stage ran, summing repeated calls
within an iteration. `_calls` counts calls; `_cpu_samples` counts active
iterations with valid CPU readings. An unavailable CPU clock produces no CPU
timing fields, rather than a misleading zero. A render-if-needed call can do no
drawing: compare it with `kms_draws_window`.

The stages are nested: do **not** add `loop` to its children, `render` to its
children, `draw` to its implementation/background/blit timings, or `timers` to
the host callback's existing timings. To account for the whole loop, use stage
**totals from one window**, not averages with different denominators. The
residual includes untimed setup
and instrumentation overhead.
The host's rolling callback window is separate, so its averages need not align
exactly with this window.

`kms_output_*`, `kms_pixel_format`, `kms_buffer_bytes` and `kms_buffer_age`
describe the output and last rendered buffer, not the higher-resolution host
raster image. `kms_dirty_pixels_window` sums Slint's reported dirty regions;
compare with output pixels × draw count to identify full-screen repainting.
`kms_flip_submissions_*` counts successful page-flip requests,
`kms_flip_completions_*` counts observed completion events, and modesets and
event-read errors have separate counters. Completions may lag submissions by a
pending frame. None measures GPU work, scanout duration, or physical display
latency. The Linux framebuffer fallback has no DRM map/flip stages.

Profiler version 2 additionally reports `kms_buffer_mode` (`direct` or `ram`),
`kms_shadow_bytes` (retained RAM pixel-storage capacity), and
`kms_copy_bytes_{window,total}`. `draw` excludes the subsequent copy; use both
when comparing paths. `background` measures only the solid Slint **window**
background, not background-shaped scene items or the host's earlier raster
clear. Non-solid brushes retain Slint's fallback and have no separate fill
sample. Subtract background from draw totals to inspect the remaining scene
rendering; that residual is not exclusively image conversion.

### Picade findings (2026-09-10)

The instrumented release was fast-deployed to `picade.local`, without rebooting:
SHA-256 `6f13d9299c4a0556c6d27603af888bfd7917deeddcf80ae3c040e2bdd3056205`.
The display is 1024×768, XRGB8888, with a 3 MiB mapped output buffer. A scale-2
host raster image is separately 2048×1536 RGB (9 MiB).

**Correction (2026-09-13):** the Pi software backend's vector `Path` drawing is
unimplemented. Historical Pi vector measurements in this document measure scene
management without the Clock geometry being painted; they are **not valid
visual-throughput comparisons** with raster. Kiosk vector selection is now
disabled. Raster measurements and explicitly CPU-only conversion benchmarks
are unaffected.

Clock used profile Off, 24-hour time and 103 primitives. Measurement order was
raster 2, raster 1, vector, raster 1 again, then raster 2 twice more. Each group
has ten status samples a second apart, except the final scale-2 group with five
samples three seconds apart. The rolling windows were full before sampling;
one-second-spaced windows overlap and are **not independent benchmark trials**.
The final group spaces windows apart. Local clock digits were not frozen.

Stage CPU totals are divided by draws in the same window, then averaged across
samples. Values are milliseconds per draw, except the explicitly marked wait
and utilization rows. Inclusive whole-loop time is not an additional cost:

| Measurement | Raster 2, first | Raster 2, final | Raster 1, repeat | Vector |
| --- | ---: | ---: | ---: | ---: |
| Timer/host CPU work | 5.0 | 5.2 | 1.5 | 0.8 |
| Slint software draw CPU | 16.5 | 14.4 | 14.3 | 11.1 |
| Map + unmap + submission CPU | 0.26 | 0.25 | 0.23 | 0.21 |
| Whole-loop CPU, inclusive | 21.8 | 19.9 | 16.2 | 12.3 |
| Page-flip wait, **wall** ms | 0.02 | 0.07 | 0.35 | 4.36 |
| Service CPU, % of one core | 99.3% | 99.0% | 96.9% | 73.7% |

The initial native-scale draw was also 14.3 ms. The intermediate scale-2 repeat
was 14.4 ms. Scale-2 drawing varied materially between launches, so do not treat
the initial 2.2 ms difference from native scale as a stable supersampling cost.
Temperature snapshots across these instrumented groups spanned 74.0–78.4°C.
Raster samples reported 1.5 GHz; vector samples reported 1.1–1.5 GHz under the
unchanged `ondemand` governor. These are snapshots, not continuous clocks or a
thermally controlled comparison. They do not establish why the first scale-2
group was slower.

Findings:

- The missing time is predominantly **CPU work inside Slint drawing**, not a
  hidden frame-rate sleep. Timer + render + dispatch totals account for almost
  all loop time. At scale 2, software drawing is about 72–76% of UI-thread CPU.
- Page-flip waits barely block at scale 2. Vector mode has spare time to wait
  for flips instead of spending the whole interval on CPU. There were no
  recorded DRM event-read errors.
- Every measured draw reported a full-screen dirty region. Buffer age was 3;
  the current backend treats ages other than 1 or 2 as `NewBuffer`. Both this
  buffer policy and publishing changed full-screen content matter when later
  introducing partial updates. These measurements do not isolate their effects.
- `/proc` samples in the later groups show roughly **768 minor faults/draw**,
  matching the 768 4 KiB pages in the output buffer, and no major faults. This
  is consistent with remapping it each frame. Those page faults happen on
  access inside `draw`, not necessarily inside the short `map` call. However,
  kernel time is only about 4–8% of process CPU in these groups: mapping/faults
  alone are not a sufficient explanation for the whole cost.
- The coarse `draw` bucket includes background painting, image sampling/format
  conversion, scene traversal and mapped-buffer writes. It does **not** yet
  identify which of those dominates. Vector rendering remains substantial, so
  neither scaling nor copying the raster image explains everything by itself.

These findings motivated the RAM-versus-mapped-output experiment below, with
separate background-fill timing. Isolating opaque image drawing can then inform
a measured bulk RGB-to-XRGB path or avoidance of redundant background painting,
without assuming GPU acceleration, lower resolution, or timer changes are
required. Keeping mappings alive is a separate smaller candidate; skipping
unchanged frames will also matter for an idle clock.

Immediately before deployment, the uninstrumented optimized build measured
5.06 ms of host callback work, a 21.86 ms callback interval and 99.1% service
CPU at scale 2. The initial instrumented group measured 4.94 ms, 21.98 ms and
99.3%. This is a sanity check that profiling did not grossly change throughput,
not a precise overhead measurement or a matched-digit performance comparison.
The idle launcher also correctly reported no draws in its window and almost
all elapsed time in blocking dispatch, with only about 0.09 ms CPU per loop.

Raw status/CPU observations, binary hashes and collection/summary scripts are
retained in `target/clock-benchmarks/kms-picade-20260910/` in the collecting
checkout. The original raster renderer, scale 2, Demo, all effect toggles,
message and 5% sound volume were restored, and a screenshot was checked outside
the timed runs. No further rendering optimization was made in this profiling
step.

## RAM-backed output experiment (2026-09-10)

The software backend can now render into a reusable, correctly aligned RAM
buffer and copy the completed frame into scanout memory. **Direct rendering
remains the default**: the measured RAM path did not recover its extra copy
cost on Picade. This is an opt-in diagnostic path, not a claimed optimization:

```sh
SPACEWARS_KMS_BUFFER=ram SLINT_BACKEND=linuxkms-software engine-client ...
SPACEWARS_KMS_BUFFER=direct SLINT_BACKEND=linuxkms-software engine-client ...
```

Set the variable before process startup; `status` reports the actual mode.
Changing the environment of an SSH command does not change an already-running
kiosk service. The default also leaves LinuxFB's existing RAM-buffer path alone.

The comparison intentionally keeps the same pixels, resolution, pixel formats,
scene rendering and page-flip scheduling. RAM mode forces `NewBuffer` rendering
and copies the **entire frame** every draw, regardless of the target buffer's
age. It does not claim that one shared RAM image is the previous contents of
each of the three display buffers. This avoids stale pixels without introducing
damage-history tracking or a partial-update optimization into the experiment.
Direct mode keeps its existing buffer-age policy. Both paths fully repainted
the screen in the measured gameplay windows.

The shadow allocation is reused for matching sizes/formats and replaced when
the pixel format changes. It adds 3 MiB on this 1024×768 XRGB8888 display; direct
mode has no shadow pixel allocation. Copying is timed separately from drawing,
while the solid window-background fill is timed within drawing. All other
scene operations in this RAM comparison use Slint's existing fallback; it does
not introduce custom texture sampling or alpha compositing.

Backend tests compare both paths with Slint's original slice renderer, not just
with each other: RGB and RGBA images, opacity, clipped/scaled images, rounded
rectangles, borders and text; XRGB8888, ARGB8888 and RGB565 output; all four
rotations; and growth/shrinkage of non-square windows. Guard pixels must remain
untouched. Separate tests check buffer reuse, whole-frame copying into rotating
targets, unsupported formats, the default/explicit mode choices, and byte/timing
accounting. The Slint dev dependency in the backend's standalone manifest is for
these headless UI fixtures; it does not add a new runtime renderer dependency.

### Measured result: keep direct rendering

Both paths were built as optimized Yocto releases and fast-deployed to the same
Picade Pi 4, without rebooting or changing the display configuration:

- RAM-default experimental binary SHA-256:
  `b7b483739dc0f204f6e31819ce0c61b228cb7bc7124b3332f2780fbb46f37d50`.
- Final direct-default binary SHA-256:
  `89ebcf78f7495e316fc8fed687140a61b1b5118e90895a5e95222958766672d6`.

Clock used Off, 24-hour time and 103 primitives. Each configuration had five
status samples three seconds apart after at least five seconds of warm-up.
Raw status was checked for actual buffer mode, renderer, raster scale, unpaused
Clock, process identity and scenario revision; filenames alone are not evidence
of the configuration. The collector now enforces these checks as well. Each
sample summarizes up to 120 completed loops, with
stage totals divided by draws in the same window. These are short live
observations with rolling windows, not independent fixed-workload trials.

| Rendering configuration | Direct draw CPU | RAM draw CPU | RAM copy CPU | RAM draw + copy CPU | Service CPU, direct / RAM |
| --- | ---: | ---: | ---: | ---: | ---: |
| Raster 2× | 16.85 ms | 15.48 ms | 2.18 ms | 17.66 ms | 99.1% / 99.3% |
| Raster 1× | 14.22 ms | 12.96 ms | 2.31 ms | 15.27 ms | 96.4% / 98.6% |
| Vector | 11.11 ms | 9.57 ms | 2.50 ms | 12.07 ms | 73.5% / 79.6% |

CPU timings are per draw; service utilization is a percentage of one core.
Direct mode has zero copy calls and zero retained shadow bytes. RAM mode copies
3 MiB per draw. Background filling is **already included** in each draw column:
it took 1.83–2.10 ms direct and 0.99–1.05 ms in RAM. Despite cheaper RAM drawing,
the extra copy exceeded the saving in all three observed configurations.
Observed flip-completion rates were approximately 44.7 / 43.1 per second at
raster 2×, 60.0 / 57.7 at raster 1×, and 60.0 / 60.0 in vector mode
(direct / RAM); these are not input-to-display latency measurements.

Clock digits were not frozen, and temperature/frequency were not controlled.
Across these groups temperature snapshots ranged from 72.5 to 78.9°C. Raster
samples reported 1.5 GHz; vector samples reported 1.2–1.5 GHz under the unchanged
governor. Earlier direct scale-2 runs varied from about 14.1 to 16.7 ms of draw
CPU between launches; the final direct result above uses the same new fill
instrumentation as RAM. Do not interpret small differences as universal or as
a tightly isolated estimate of memory-cache effects. The useful conclusion is
**no demonstrated net win from the extra RAM frame and copy**, so it is not
enabled by default.

The background accounts for only part of drawing: after subtracting it, RAM
still spent roughly 8.5–14.5 ms per draw on the rest of Slint's scene work. Both
paths still incurred about 768 minor faults per draw and no major faults, with
kernel time only about 5–8.5% of process CPU. Moving writes into the copy stage
does not eliminate the mapped-output cost, and neither faults nor the solid
background alone explains the remaining time. The next experiment should
isolate and optimize Slint's opaque RGB-image drawing path, comparing identical
pixels at native and scaled sizes before changing production behavior. Vector
cost also needs accounting; this result does not attribute all remaining time
to image conversion.

The six validated reports, collection/summary scripts, build/deployment logs,
test results and restored status are retained in the collecting checkout under
`target/clock-benchmarks/kms-ram-picade-20260910/`. The final direct-default build
is deployed. Raster 2×, Demo, all six event toggles, 24-hour time, Clock wave,
`SPACE WARS` and unmuted 5% volume were restored; no Pi 5 target was changed.

## Opaque RGB blit experiment (2026-09-10)

The next experiment specializes image drawing through Slint's existing
`TargetPixelBuffer::draw_texture` hook in the **LinuxKMS software backend**. It
does not change the scenario rasterizer, GPU backends, or the desktop Winit
backend. It accepts only opaque RGB8 textures without tinting, tiling or
rotation, with an exact 1:1 or 2:1 source-to-destination ratio on each axis.
Source dimensions are limited to 4096 pixels per axis, with pixel-aligned,
representable strides and coordinates, to preserve Slint's fixed-point limits.
Other operations return to Slint's original renderer without writing pixels.

For these integer ratios, Slint's fixed-point nearest-neighbor sampling reduces
to fixed-size RGB chunks. The specialized loop converts them directly to the
target pixel format, with no intermediate image or destination reads. It still
honors source crop/stride, destination placement, clipping and partial damage.
It does not skip background painting or change repaint/page-flip scheduling.
The RAM-output experiment remains separate and opt-in.

Set the texture implementation before application startup:

```sh
SPACEWARS_KMS_TEXTURE=generic SLINT_BACKEND=linuxkms-software engine-client ...
SPACEWARS_KMS_TEXTURE=rgb SLINT_BACKEND=linuxkms-software engine-client ...
SPACEWARS_KMS_TEXTURE=compare SLINT_BACKEND=linuxkms-software engine-client ...
```

`rgb` is the default, based on the paired Picade comparison below. `generic`
provides a rollback/comparison without changing the other presentation work.

Profiler version 4 reports the selected `kms_texture_mode`, handled
`kms_rgb_blits_{window,total}`, written `kms_rgb_pixels_{window,total}`, and
`kms_rgb_blit_*` timings. Blit time is **included in `draw`**, not additional to
it. Rejected/fallback textures are not counted or timed as RGB blits. A handled
texture with an empty clipped region can count as a blit with zero pixels.
The mode alone does not prove a scene uses the fast path; check these counters.

`compare` alternates generic and RGB-optimized **frames**, drawing each frame
only once. It is a diagnostic mode, not a shipping default. This lets both paths
run in the same process, with interleaved temperatures, frequency and scene
content. Because the output ring has three buffers, each path visits all three.
`kms_draw_generic_*` and `kms_draw_rgb_*` separately time the whole Slint draw;
each is included in `draw`. Compare their per-active-iteration CPU means, or
divide their CPU totals by their own valid sample counts, **not** by the total
number of frames from both paths. In steady-state Clock there is one draw per
active iteration. Clock digits still change, so this is not a frozen-scene
microbenchmark; use Off and validate that no effect is active throughout.

### Fixed-content benchmark and pixel tests

A headless backend test compares generic and specialized drawing into the same
1024×768 XRGB RAM buffer. Fixtures are a background-only window, a native-size
RGB image, and a 2048×1536 image reduced by exactly two. It measures complete
Slint draws (including the background), not the engine's rasterizer or DRM
presentation. Each mode warms up for ten frames, then measures 100 frames, with
four repeats and alternating mode order. Image content is fixed, profiling is
inactive, and there are no pass/fail timing thresholds:

```sh
CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
  cargo test --release --locked \
  --manifest-path vendor/i-slint-backend-linuxkms/Cargo.toml \
  --features renderer-software --lib benchmark_opaque_rgb_presentation \
  -- --ignored --nocapture
```

The first optimized desktop run measured roughly 0.025 ms for background-only
drawing in either mode, 0.645 → 0.299 ms for the native image, and
0.654 → 0.313 ms for the 2:1 image. These are RAM microbenchmark results, not
claims about desktop application speed or Pi display performance.

Correctness tests compare against Slint's original slice renderer. In addition
to the earlier full-window matrix, 640 comparisons cover independent X/Y
integer scales, source cropping with padded rows, negative destination offsets,
clipping, output row padding/guards, both target pixel representations, all
rotations, alpha images, opacity, tinting, tiling, fractional scales and sources
beyond the fixed-point fast-path limit. They assert that eligible images
actually use the specialized path and rejected images leave the buffer
untouched before fallback. A separate eight-frame,
two-renderer test compares partial redraws with overlapping and disjoint damage
against the original renderer. Mode parsing and profiling counters have tests.

### Paired Picade comparison

The comparison release has SHA-256
`65d7c019fe4e256231027bc0b5d49b116ff0eb07cc30c21b37c6fb0209aa210a`.
Clock used Off, 24-hour time, 103 primitives and direct 1024×768 XRGB8888 output.
Each configuration warmed up for five seconds, then collected six status samples
three seconds apart. The same process alternated generic/RGB frames throughout;
neither mode drew a second copy of the frame. The means below pool each mode's
CPU totals and divide by that mode's valid CPU sample counts.

| Clock presentation | Generic draw CPU | RGB-enabled draw CPU | Saving |
| --- | ---: | ---: | ---: |
| Raster 2×, 2048×1536 source | 16.53 ms | 14.85 ms | 1.68 ms / 10.2% |
| Raster 1×, 1024×768 source | 14.93 ms | 11.39 ms | 3.54 ms / 23.7% |
| Vector, no eligible RGB blits | 11.09 ms | 11.29 ms | No demonstrated gain |

Each RGB-enabled raster frame handled one full-screen blit; generic frames
handled none. Vector is a negative control: it does not use the fast path and
its small difference is not evidence of an improvement. These are **whole Slint
draw** savings, not equivalent percentages of total application CPU or latency.
The alternating workload completed about 47 flips/s at raster 2× and 60 flips/s
at raster 1×/vector; these are mixed-mode throughput figures, not pure RGB-mode
performance.

Earlier separate-process measurements varied enough to obscure the scale-2
gain (generic draw 14.42 ms versus RGB 14.83 ms). That motivated the same-process
comparison rather than selecting a favorable launch. Temperature snapshots
ranged from approximately 72–76°C, and frequency snapshots from 1.3–1.5 GHz;
the governor was not changed. Interleaving reduces launch/cache/thermal bias but
does not freeze clock digits, control frequency, or turn rolling status windows
into independent trials. Retain the raw reports when interpreting small changes.

The specialized blit itself takes approximately 3.23 ms at scale 2 and 1.83 ms
at scale 1. Independent RGB-only runs still leave about 8–10 ms of Slint drawing
after subtracting both the timed window background and blit. This residual
includes other scene rendering/setup; it is **not** measured image conversion
or a demonstrated DRM wait. The optimization helps, but does not explain all
of the remaining display cost.

The final RGB-default release has SHA-256
`a6c94e135ff2a6e82ce4041ba504df8d166db62ce737c8eebb01b48f2ed8f2c6`.
A five-sample, three-second-spaced follow-up at raster 2× measured 14.78 ms draw
CPU, 3.21 ms in the RGB blit, 1.82 ms in the window background, and 4.85 ms in the
host callback. It still used about 99% of one core, with roughly 20.2 ms between
frames (about 50 FPS). It handled one optimized blit per draw with no shadow
buffer or copy. This verifies the deployed default, not another paired trial.

### Falling as a comparison workload

Falling was measured in the same comparison process, with the same display and
six samples three seconds apart after warm-up. This is the **title screen**, not
an active-gameplay benchmark. Sound was muted to avoid playing music during the
measurement; the emulated APU and audio output thread remained active.

Falling uses a separate NES runner thread and the native-video path, rather than
Clock's scene generation and rasterization. Its 256×240 indexed framebuffer is
expanded into a reused RGB8 buffer (180 KiB), cropped to 256×224, then displayed
by Slint using aspect-preserving nearest-neighbor upscaling. Clock's scale-2
source is 9 MiB. The launcher's raster/vector and raster-scale fields do **not**
select Falling's native-video rendering path.

| Falling title-screen measurement | Result |
| --- | ---: |
| Displayed page-flip completions | 60.0/s |
| Reported emulated frames | 60.0/s |
| Whole process CPU, one core = 100% | 154.6% |
| UI/main thread CPU | 84.4% |
| NES runner thread CPU | 68.7% |
| Audio output thread CPU | 1.2% |
| Slint draw CPU per draw | 13.05 ms |
| Window background CPU, included in draw | 1.94 ms |
| Queued callbacks CPU per draw, including video conversion/presentation | 0.66 ms |
| Timer CPU per draw | 0.067 ms |
| Page-flip wait wall time per draw | 2.48 ms |

Process CPU uses systemd CPU-accounting deltas; thread CPU uses `/proc` task
user/kernel tick deltas over the same collection interval. Stage values pool
the backend windows and normalize by actual draw count, not event-loop count:
native-video wakeups also produce loops without a draw. Callback time includes
all queued work and is not an isolated measurement of palette expansion. The
Clock-specific host callback fields are absent for this path, **not zero**.

There were zero optimized RGB blits: fractional upscaling is deliberately left
to Slint's original sampler. Generic/RGB-enabled draws measured 13.06/13.04 ms,
consistent with both using the same fallback. Temperature snapshots were
72–75°C and frequency snapshots 1.3–1.5 GHz. A screenshot taken outside the timed
run verifies the title-screen workload, not physical scanout correctness.

Falling therefore demonstrates that Clock's high-resolution rasterizer is not
necessary for substantial UI CPU usage. Its emulation is additional parallel
work, while software image scaling and the rest of Slint's scene drawing still
consume most of the UI-thread budget. Further attribution inside the remaining
draw work is needed before choosing the next optimization; this comparison does
not establish that all of that time is scaling.

Raw reports, collectors, pooled timing summaries, binary manifests, test/build
logs and the Falling screenshot are retained in the collecting checkout under
`target/clock-benchmarks/rgb-blit-picade-20260910/`. The RGB-default release was
fast-deployed to Picade without a reboot. Clock Demo, raster 2×, all six effects,
24-hour time, Clock wave, `SPACE WARS`, and unmuted 5% volume were restored.
The Pi 5 target was not changed. Validation passed 930 workspace tests (20
display-dependent tests skipped), 18 backend tests, and the explicitly run
release presentation benchmark. The backend tests include the pixel-equivalence
matrix and partial-damage checks described above.

### Follow-up: attributing the remaining draw cost

The [software presentation lab](presentation-performance-lab.md) adds nested
draw attribution and identical frozen-image comparisons against a bare window.
Its diagnostic Picade build measured **8.97 ms in dirty-region calculation**
inside Clock's 14.85 ms draw, and 6.90 ms inside Falling's 13.26 ms draw. This
accounts for much of the previously unattributed time above.

The full UI also adds about 7 ms when drawing identical frozen pixels in RAM,
including a background-only fixture. Quartering output pixel count does not
remove that cost, nor does disabling the detailed timers. The next target is
UI-tree/bounds bookkeeping, particularly inactive menus. No repaint-policy
optimization has been made in this follow-up; see the lab for raw-report
locations, controls, limitations and the next experiment.

The subsequent conditional-panel experiment removes inactive menus and HUD
subtrees from the application's item tree, while retaining settings and focus
state in the root window. Live Clock dirty-region CPU falls to about 0.06 ms,
whole draw CPU to 7.06 ms, and process CPU from 99% to 77% of one core while
reaching 60 FPS instead of about 49. Falling also benefits. Rendering resolution
and visual output are unchanged; 34 before/after menu PNGs and frozen-image
checksums match. See the [conditional-panel results](presentation-performance-lab.md#conditional-panel-experiment-2026-09-10)
for repeat runs, controls, thermal caveats and lifecycle coverage.

## Final performance-batch checkpoint (2026-09-10)

The complete matrix was rerun after all three optimizations: bulk RGB fills and
background folding, the guarded LinuxKMS RGB blit, and conditional UI panels.
The deployed Picade release is
`8d9e714b108298e088991e71702a2dd287bddebe0d2813e0c44975f478bef98d`.
The desktop release is
`d97eccf57ee391e15e086064ed5319512876d657371d599165fbf8f86ab3e65a`.

Each machine completed 42 independent runs and 37,800 measured frames: all
seven cases, scales 1 and 2, three repeats, seed 7, 1024×768 viewport, Clock
Wave, fixed 08:08, two simulated warm-up seconds and 15 measured seconds. The
Pi kiosk stayed at its idle launcher; local build/test workloads started only
after the desktop measurements finished. Every CSV contained the expected 900
measured frames and matching fixture/dimension metadata. Event-active frame
counts and maximum body counts agreed across repeats and both machines.

Median per-run mean milliseconds per frame on Picade, compared with the
initial baseline above:

| Fixture | Initial 1× | Final 1× | Initial 2× | Final 2× |
| --- | ---: | ---: | ---: | ---: |
| Idle | 3.575 | 1.509 | 11.969 | 5.383 |
| Falling | 3.950 | 1.954 | 12.853 | 6.199 |
| Color Cycle | 3.574 | 1.558 | 12.137 | 5.401 |
| Meltdown | 3.706 | 1.683 | 12.600 | 5.850 |
| Duck | 4.087 | 1.877 | 13.538 | 6.433 |
| Marquee (Clock Wave) | 3.693 | 1.513 | 12.228 | 5.452 |
| Digit Slide | 3.666 | 1.565 | 12.326 | 5.479 |

This confirms the earlier raster gains across the complete effect matrix:
about **2.0–2.4× faster** than the initial baseline. Desktop final means range
from 0.121–0.200 ms at 1× and 0.319–0.516 ms at 2×. These headless measurements
cover stepping, scene construction and CPU raster preparation, including idle
and recovery phases. They **exclude Slint display drawing and page flips**;
the later presentation optimizations are validated by the separate frozen-image
and live measurements above, not by these CSVs. This is not evidence that every
active effect sustains 60 displayed FPS.

Picade endpoint temperature readings were 74.5–77.4°C, with `ondemand` frequency
snapshots of 0.9–1.5 GHz. This checkpoint did not rerun the initial binary or
control frequency continuously; use the paired and baseline-recheck trials in
the earlier sections for attribution, not small differences between this table
and those trials.

Raw CSVs, environment snapshots, binary metadata, the summary script and test
logs are retained in this checkout under
`target/clock-benchmarks/final-performance-picade-20260910/`. Picade was restored
to unpaused Clock Demo, raster 2×, all six effects, 24-hour time, Clock Wave,
`SPACE WARS`, and its original unmuted 5% volume. No new deployment, service
restart, reboot, or Pi 5 change was needed for this checkpoint.

Final validation passed 936 workspace/all-target tests, all 20 display-dependent
UI functional tests under Xvfb, and 19 vendored LinuxKMS tests. The standalone
backend's explicit timing benchmark remains opt-in. Rust 1.89 formatting,
whitespace checks, and the strict NES/Falling CI Clippy check passed. Client
Clippy completed with existing warnings; it is not a warning-free check.

## Regression coverage

```sh
cargo test --locked -p engine-client --test benchmark_headless
cargo test --locked -p engine-client every_fixture_repeats
cargo test --locked -p engine-client host::profiling
```

Tests check deterministic action/frame replay, complete-cycle cleanup, zero
physics bodies/colliders for Digit Slide, CSV alignment and dimensions, untouched saved
settings, warm-up reset equivalence, bounded live samples and size-change reset.
The CLI tests remove both display environment variables and assert no timing
thresholds. Existing display-dependent Clock workflows cover the normal UI.

Raster correctness tests (`cargo test --locked -p engine-client raster::tests`)
compare bulk RGB fills against ordinary slice filling, including short spans,
partial blocks and unaligned starts. Background folding is checked against the
original clear-then-draw path, including partial/transparent backgrounds,
strokes, winding, layer ordering, buffer reuse and resize. All six Clock effects
are sampled through their active and recovered phases at landscape, portrait,
and fractional-aspect viewports and must produce identical RGB pixels.

The vendored backend's library tests cover bounded/completed windows, CPU-clock
unavailability, counter semantics, repeated-stage aggregation, scope cleanup on
early return, and disabled profiles. There are no machine-speed thresholds:

```sh
cargo test --locked --manifest-path vendor/i-slint-backend-linuxkms/Cargo.toml \
  --features renderer-software --lib
```

This is also run by Linux CI and requires the Linux input/display development
libraries listed in that job. The actual `pi-kiosk` build additionally needs
libseat; the Yocto application recipe provides all target dependencies.
