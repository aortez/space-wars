# Spacewars atmosphere checks (#435)

The default GPU path held a median of 60 FPS in the Pi 4 asteroid
match, with occasional late frames. Software rendering on that unit
missed budget, especially with both ships near their planets. Keep
[#435](https://github.com/aortez/space-wars/issues/435) and
[#50](https://github.com/aortez/space-wars/issues/50) open for the
rendering follow-up and a shipping-build recheck.
See the [field model and limits](spacewars-atmospheres.md) and
[late-match measurements](../picade-late-match-physics.md) for #194.

## What changes in the game

Seed 7 gives Thin, Airless and Thick in planet order. The blue and amber
fades behind the two ships are visible from launch. These two captures
come from the production client at the first second of an autonomous
match. Each bot makes its own decisions as the round develops.

| Atmospheres On | Atmospheres Off |
| --- | --- |
| ![Blue and amber layers at launch](../screenshots/spacewars/atmospheres-on.png) | ![Same seed with clear skies](../screenshots/spacewars/atmospheres-off.png) |

With the match key absent, Settings showed On. Selecting Off and starting
Play saved it. A fresh client loaded Off. Quitting partway through editing
the launcher without starting a game discarded that edit. In gameplay,
pause held the tick fixed, resume advanced it, Restart and Play Again kept
seed 7, and New Match changed the seed and kept Off. A separate five-second
autostart ran two consecutive bot matches with different seeds and air On.

## Reproduction

Tested the instrumented source at `3cdfebb4` (tree `45020ae4a6ec3692cf146ca819eb0ac9f7a07a4d`) on main
`16bb29e6`. Local captures and full logs stay outside Git in
`air-qual-AlUvbE`. Desktop SHA-256 prefixes are `800e7c7f99d1b80e` for
engine-client and `2e2e383cc373f8cb` for spacewars-cli. Use a new process
for each preset. The draw counters accumulate over the process lifetime.

```sh
cargo build --locked --profile ci -p engine-client --bin engine-client -p spacewars-cli --bin spacewars-cli
base=$(mktemp -d)
python3 tools/atmosphere-presets.py "$base/presets"
mkdir "$base/session"
cp "$base/presets/storm-on.toml" "$base/session/settings.toml"
export SPACEWARS_CONTROL_SOCKET="$base/control.sock"
SPACEWARS_AIR_PROFILE=1 SLINT_BACKEND=winit-software \
  target/ci/engine-client --config-dir "$base/session" --fullscreen --seed 7 \
  --renderer raster --raster-scale 1.0 --ignore-physical-controllers
```

Run on an 800×600 X11 screen. Select Play and use
`target/ci/spacewars-cli --socket "$base/control.sock" status` from
another shell with the same base directory. Wait for `match_seed=7` and
check `match_atmospheres`. Sample once per second. For the repeat preset
let autostart launch the match. The settings generator writes water,
loose dirt, 320 m views, a normal starfield and a 60 s round except where
noted. Each pair differs only by `spacewars_match.atmospheres`.

| Preset | Seats | Dirt | Events |
| --- | --- | --- | --- |
| quiet | Rule / Planner | Round | No arrivals, 27 s observation |
| storm | Destination / Value | Weak Angular | Heavy every second, full round |
| shots | Human / Human | Round | No arrivals, virtual inputs, pause and resume, 12 s observation |
| repeat | Recovery / Value | Angular | No arrivals, 12 s round |

For shots, send `input press BUTTON --player SEAT --hold-ms 650 --expect-screen gameplay`
through the same CLI. For seat 1 then seat 2, press south, west and
left-shoulder to thrust, launch a missile and fire the laser. Confirm
automatic release, then use `host pause` and `ui activate pause.resume`.
These commands test game routing. The launcher also responded to
keyboard arrows, the virtual Picade profile and pointer taps at both
800×480 and 1024×768.

## Fixed inputs and pilots

```sh
SPACEWARS_AIR_PROFILE=1 cargo run --locked --profile ci -p scenario-spacewars --features terrain-recovery --example atmosphere_qualification
cargo test --locked --profile ci -p engine-rapier --lib world::drag
cargo test --locked --profile ci -p scenario-spacewars --features terrain-recovery --lib atmosphere
cargo test --locked --profile ci -p spacewars-ai --features terrain-recovery --lib atmosphere
SPACEWARS_AIR_PROFILE=1 cargo test --locked --profile ci -p engine-client --bin engine-client paired_atmosphere_matches -- --ignored --nocapture --test-threads=1
```

The [fixed run](../../scenarios/spacewars/examples/atmosphere_qualification.rs)
uses identical commands on both seats at 60 Hz. From tick zero, use
half-open intervals for thrust [10, 140), swept wings [88, 123), brake
[140, 250), cannon [21, 160) and laser [60, 80). Stop Heavy arrivals after
20 s, then let debris settle for 40 s. Round and Weak Angular both gave
three shells per seat. With air, the two ships left their layers at ticks
110 and 130. In all four passes the terrain audit conserved 61,512 cells
at ticks 160, 1200, 2400 and 3600. No drag application was rejected.
With air, Weak Angular reached 90 bodies and 60 loose cells, deposited
123 and ended with zero loose. Round ended with three still loose.

The workstation and both Pis matched on all 16 reported checkpoints
per machine, including crossing ticks, rounds, contacts, deposits, loose
cells and body counts. The Pi replay used the same Yocto libraries and
ThinLTO settings as the test client (SHA-256 prefix `8a85050f9e5d51af`).
It ran at low priority with Clock restored, so its timings are excluded
from the live measurements. The separate three-minute dry arena comparison
also passed with air Off on seeds 0, 7 and 42.

The [field tests](../../scenarios/spacewars/src/atmosphere/tests.rs)
check stationary, translating and rotating fields. The [match fixtures](../../scenarios/spacewars/src/surface_sortie/tests/match_tests/atmosphere.rs)
cover recoil, range, aiming, unchanged laser trace and charge, single
hits on boundary crossings, full dirt pools, hull loss, changing geometry
and retiring fragments. The [recovery tests](../../scenarios/spacewars/src/surface_sortie/tests/recovery_tests.rs)
exercise pilot transfer, pod landing, claim, rebuild and departure. The
model prescribes radial density and samples translational drag at the
center of mass. These V1 measurements used calm air. To repeat them,
turn [Wind](spacewars-atmospheres.md#prevailing-wind-436) off. The
model omits wakes, shielding, lift, aerodynamic torque and heating.

Both [pilot trials](../../crates/engine-client/src/client_scenarios/surface_sortie/mission/atmosphere_trials.rs)
passed, covering five one-minute pairs and two three-minute pairs.
Both seats flew in every run. On the longer runs both landed, and with
air both finished owning a planet. On seed 2 the Value pilot reported
no standing site with hatch access under both settings. The bots make
different choices after launch, so differences in body counts and cost
include changes in play.

## Desktop timing

The table uses the median of distinct live FPS and UPS snapshots. The last
three timing columns show the **highest reported rolling p95** for each
quantity in milliseconds. Windows cover up to 120 callbacks or ticks and
can overlap. Exclude game over. Submitted frames on Xvfb do not measure
panel flips. Each recorded run used a software raster at 1×, worker mode,
a 15 FPS screen recorder and periodic screenshots. Other builds shared
this workstation.

| Run | FPS | UPS | Peak RSS MiB | Peak bodies / loose cells | Interval | Simulation | Both bots |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Quiet Off | 59.75 | 60.30 | 86.2 | 10 / 0 | 16.861 | 0.651 | 0.196 |
| Quiet On | 59.60 | 60.25 | 86.1 | 10 / 0 | 17.215 | 0.608 | 0.211 |
| Storm Off | 59.50 | 60.10 | 92.4 | 193 / 129 | 17.737 | 3.539 | 1.916 |
| Storm On | 59.30 | 60.10 | 91.9 | 149 / 91 | 29.179 | 4.268 | 2.009 |
| After shots Off | 58.50 | 60.20 | 88.4 | 11 / 0 | 16.878 | 0.540 | — |
| After shots On | 59.25 | 59.85 | 88.7 | 11 / 0 | 19.809 | 0.597 | — |

In the recorded storm with air, the highest rolling drag p95 was 85 µs.
Sampling reached 7 µs, geometry lookup and projection 31 µs, and impulse
calculation and application 8 µs. These maxima can come from different
ticks. Total drag includes registration, field and cache maintenance.
Bots include sensing, policies and planning. The process totals for band
generation and raster blending grew by 6 and 843 µs per submitted frame
respectively, versus 4 and 332 µs in quiet flight. Use differences in
`air_bands_ns` and `air_raster_ns` divided by the change in `frames_total`.
These CPU timers include measurement overhead and exclude GPU execution.

The recorded storm missed the 16.67 ms frame target. At tick 482, FPS
fell to 46.9 while simulation continued at 59.9 UPS. In that window the
host callback p95 was 8.129 ms, simulation 1.815 ms and drag 0.016 ms.
No sampled worker backlog drops or rejected participants appeared in
any of the six recordings.

On a second pass with no screen recorder or screenshots, the storm ran
On then Off. Median FPS was 59.5 and 59.1, with minima of 57.5 and 46.5.
The highest interval p95 was 16.966 and 23.334 ms respectively. The
workstation still had concurrent compilation. A slow interval also occurs
in vacuum. Check the device flip traces and the time outside the callback
before attributing it to one subsystem. For software rendering, profile
the constant-opacity interior of each disk separately from the gradient.
A full-coverage scanline can reuse a constant alpha while retaining the
existing edge, terrain holes and all bodies.

## Raspberry Pi results

The [Pi 4 Picade](../screenshots/spacewars/atmospheres-picade.png)
ran at 1024×768. The [Pi 5 HyperPixel](../screenshots/spacewars/atmospheres-hyperpixel.png)
ran at 800×480 with 90° rotation. Both used two panes, 1× raster scale,
the normal simulation worker, the ondemand governor and a 60 Hz target.
All 24 launches used the same 64-bit client and CLI. Each run started a
fresh process from Play with isolated settings.

These are measurements of a test build. The full release compiler was
terminated twice, once at about 22 GiB resident. For the client binary
I reused the Yocto recipe's Rust 1.100.1 cross toolchain, generated Slint
code, sysroot and release libraries for `pi-kiosk-gpu` with the final rustc
settings `-C opt-level=3 -C lto=thin -C codegen-units=4 -C debuginfo=0`.
The shipping recipe uses fat LTO and one codegen unit. The executable
reports `d56e4a8f9fab`, the same source tree as `3cdfebb4` before rebasing
onto the merged pilot work. The SHA-256 prefixes are `7cbbe160e22e9f80`
for engine-client and `cdccfc99ef24a2e7` for spacewars-cli.

Each pair below reads **Off / On**. FPS and UPS are the median live
status readings from tick 120 until game over or the observation limit.
The interval is the highest rolling host interval p95. Peak RSS uses all
process readings and the verified 4 KiB page size. A status poll can
miss short peaks. There was one run per condition, with screenshots and
profiling enabled. The two settings can give different collisions and
amounts of debris even with identical starting conditions.

| Device | Renderer | Workload | FPS | UPS | Highest interval p95 (ms) | Peak RSS (MiB) |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| Pi 4 | GPU | Quiet | 60.0 / 60.0 | 60.0 / 60.0 | 16.85 / 16.91 | 77.6 / 78.0 |
| Pi 4 | GPU | Storm | 60.0 / 60.0 | 60.0 / 60.0 | 25.50 / 27.94 | 116.1 / 109.3 |
| Pi 4 | GPU | Shots | 60.0 / 55.1 | 60.0 / 60.0 | 17.33 / 33.56 | 76.6 / 76.3 |
| Pi 4 | Software | Quiet | 60.0 / 59.7 | 60.0 / 60.0 | 19.98 / 33.55 | 67.9 / 69.2 |
| Pi 4 | Software | Storm | 52.0 / 49.0 | 60.0 / 60.0 | 31.96 / 35.63 | 74.1 / 73.8 |
| Pi 4 | Software | Shots | 57.0 / 35.7 | 59.9 / 60.0 | 23.78 / 30.16 | 62.8 / 62.9 |
| Pi 5 | GPU | Quiet | 60.3 / 60.0 | 60.3 / 60.2 | 16.77 / 16.73 | 80.0 / 81.0 |
| Pi 5 | GPU | Storm | 59.7 / 59.5 | 60.1 / 60.1 | 16.79 / 16.82 | 128.4 / 127.2 |
| Pi 5 | GPU | Shots | 59.9 / 59.5 | 59.9 / 59.9 | 16.77 / 16.73 | 79.5 / 79.5 |
| Pi 5 | Software | Quiet | 60.1 / 60.1 | 60.1 / 60.2 | 16.76 / 16.82 | 63.1 / 64.8 |
| Pi 5 | Software | Storm | 60.1 / 60.1 | 60.1 / 60.1 | 16.73 / 16.76 | 68.6 / 68.8 |
| Pi 5 | Software | Shots | 60.1 / 60.1 | 60.1 / 60.1 | 16.79 / 16.72 | 60.7 / 61.0 |

All eight storm runs reached game over. With the GPU enabled, KMS traces
showed a new frame on the next refresh 96.7% / 96.7% of the time on Pi 4
and 99.3% / 99.2% on Pi 5. The 95th percentile flip interval was 16.7 ms
in all four. Software numbers measure submitted frames. In the Pi 4 GPU
storm the peak sampled body counts were 193 / 155 and the loose cell
counts were 129 / 95. The worker reported no dropped backlogs and the
sampled drag windows had no rejections.

For the storm with air, the table shows milliseconds. Simulation through
Impulse are the highest rolling p95 per tick. Bands and Raster are mean
CPU times per submitted frame. The GPU path submits the shell with other
geometry, so the band timer covers generating primitives and excludes GPU
execution. Separate window maxima do not add up to one tick.

| Device | Renderer | Simulation | Bots | Drag | Sample | Projection | Impulse | Bands | Raster |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Pi 4 | GPU | 16.252 | 8.503 | 0.425 | 0.043 | 0.151 | 0.033 | 0.034 | — |
| Pi 4 | Software | 13.684 | 7.682 | 0.290 | 0.024 | 0.111 | 0.025 | 0.033 | 2.615 |
| Pi 5 | GPU | 5.885 | 3.126 | 0.145 | 0.014 | 0.057 | 0.014 | 0.008 | — |
| Pi 5 | Software | 5.444 | 3.486 | 0.120 | 0.011 | 0.045 | 0.011 | 0.010 | 0.561 |

The Pi 4 ranged from 63.8 to 70.6 °C and the Pi 5 from 45.2 to
50.1 °C. No under-voltage alarms were sampled. The image did not
report firmware throttle flags. One local monitoring session ended
during the software storm. Both on-device services completed and
restored the installed kiosks. Their retrieved traces include game over.

The Picade's virtual controller profile and a synthetic Linux touch device
on the HyperPixel each toggled the focused Atmospheres row On → Off → On
before software Play. The synthetic tap reached the rotated panel control
through libinput. The two-player runs exercised both human seats, automatic
button release, pause and resume. All 48 presses released on time and
all eight resumed matches advanced. The activation reply still described
the pause menu, so the script now waits for gameplay explicitly. The
physical switches and real touch panel still need a hands-on check.

### Performance follow-up

- **Pi 4 software rendering.** The storm ran below 60 FPS under both
  settings. Shell blending alone averaged 2.615 ms per frame with air.
  The shots test kept both views near the planets. Blending reached
  9.588 ms per frame in that run and median FPS fell from 57.0 to 35.7.
  Use that short case first.
  In the [raster path](../../crates/engine-client/src/raster/atmosphere.rs)
  try one constant alpha for each fully saturated row interior and keep
  the current distance calculation at the edge. Compare pixels through
  craters as well as in open sky. Retest the same captures on both Pis.
- **Pi 4 late-match pacing.** With the GPU, the simulation reached a
  rolling p95 of 19.429 ms even with air Off. Around tick 3396 the
  physics and lifecycle p95 values were 6.497 and 5.584 ms. With air On,
  around tick 3338 the KMS render p95 reached 26.711 ms while drag took
  0.332 ms at p95. Use the last ten seconds of seed 7 as a short #194
  reproduction. Trace body and terrain updates alongside GPU encode,
  submission and flip waits before changing the solver. Preserve full
  contact quality and every participant.

### Repeat on the kiosks

Stage the executable pair, the generated presets and
[capture script](../../tools/match-live-capture.sh) under a fresh
`/tmp/spacewars-match-*` directory on each unit. The temporary service
override takes over the screen. Schedule exclusive use first. With the
staging directory in `$root`, a single run uses

```sh
sudo env MATCH_CAPTURE_PRESET=storm-on MATCH_CAPTURE_BACKEND=linuxkms-femtovg \
  "$root/match-live-capture.sh" "$root" gpu-storm-on worker 7 68
```

Use unique run names. Run quiet for 25 s on the GPU and 24 s in software,
storm with a 68 s limit, and shots for 16 s including the inputs. Run
the other setting for each and reverse order on `linuxkms-software`.
Use the `atmosphere` entries in the JSON generated on the workstation
by `python3 tools/match-live-summary.py RUNS_DIR --json OUT`. Supply one
directory per device with a subdirectory for each capture. Keep all raw
files private. After the runs, both units returned to Clock at about
60 FPS. The installed client and settings hashes and service overrides
matched the initial values. The temporary files were removed. There was
no reboot or OTA publication.
