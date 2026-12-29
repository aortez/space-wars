# Grass in Spacewars matches (#304)

The original #304 results below describe the first grass rollout.
[Clipping recovery](#clipping-recovery-352) has its own trial and measurements.

**Plants defaults to Off.** Existing settings without a Plants key also
start Off. Turning it on requests up to two small patches on the next
world build. Changing the preference during a round leaves the live soil,
tissues and clock alone. A rematch rebuilds from its seed. A new match
draws a new seed. Rebuilding with Plants Off restores ordinary terrain.

The planted 10-minute round held about 60 FPS on desktop and the Pi 5.
On the Pi 4 it reached 56.1 FPS at the median, with slower stretches
late in the fight. The matched damage test held 60 FPS on that same
GPU. See [results](#results) for the controls and remaining uncertainty.

## What to replay

[Generate the presets](../../tools/atmosphere-presets.py) with
`python3 tools/atmosphere-presets.py --plants "$out/presets"`. Both
players have 320 m views. Water, atmospheres and normal stars are on.
No asteroids arrive. Both seats start in ships. Each pair changes only
`spacewars_match.plants`. The missing-key preset uses the match settings
with that key omitted.

| Presets | Seed | Seats | Dirt | Limit | Initial occupied cells | Planted hash |
| --- | ---: | --- | --- | ---: | ---: | --- |
| match-off, match-on, match-missing | 7 | Rule, Planner | Round | 600 s | 61,512 | `fbe4b6f78420c3cc` |
| cut-off, cut-on | 42 | Human, Human, no inputs | Angular | 60 s | 92,351 | `081e79c4ea4d7100` |

Seed 7 admits planets 0 and 1 after 86 refused sites. Seed 42 admits 2
and 0 after 54 refusals. On each admitted planet exactly 14 rock cells
become soil, material 4 with hardness 60. A patch is 7 m across and 2 m
deep. It starts with three size-two roots, two size-one runners and three
size-two shoots. Each patch has 84 units each of nutrients, water and
energy, all tissues at 100 health. At creation no resources have been
collected. The [admission tests](../../scenarios/spacewars/src/surface_sortie/grass/tests/matches.rs)
check seeds 0 through 15 and 42 against the original planets, ore, actors
and garrison. A blocked seed 7 refuses all 600 candidates without
installing any soil, damage records or plant runtime.

The planting version is `5350415253450001`, the shared grass policy
`6772617373000002` and physiology version 3. A new root, runner or shoot
costs 6, 2 or 4 of each resource. Development costs 10 of each per size.
An unobstructed shoot gets 1,000 light, with 250 required locally. After
60 seconds of shade a shoot loses one health per second even if connected.
See [growth, upkeep, recovery and captures](../plants.md#grass-on-a-spacewars-planet-299)
and [material match rules](../plants.md#grass-in-material-matches-303).

Each planet gets at most 4 × 25 × 2 placement attempts. The two patches
share 42 tissue slots including dead tissue and clippings, at most 21
per support. Every 60 physics steps permit one light batch and one growth
intent across the world. Samples age at most 59 steps. The light pass
admits at most 2,048 bodies and 2,048 colliders, with 131,072 shape and
vertex visits and 64 footprint slots. Contacts have 512 visits per step.
Weapon visibility gets 65,536 visits per step. A refused growth site is
an ordinary policy decision. A discarded light batch, contact search
or visibility ray is counted separately.

## Repeatable damage

| Full bed at 30 seconds | Two seconds after the cut |
| --- | --- |
| ![Seven shoots on continuous soil](../screenshots/spacewars/match-before-cut.png) | ![Three shoots on the bank, three on a fragment and one in the gap](../screenshots/spacewars/match-after-cut.png) |

At step 1,800, both runs queue the same three capsule strokes through
planet 0 around cell (36, 2). The control never searches for a planting
site. The first subsequent physics step applies the cut. Nine cells are
removed and a three-column fragment breaks free. The 42-tissue bed
loses three connections, with three detached tissues in two clippings.
The [qualification code](../../scenarios/spacewars/src/surface_sortie/grass/qualification.rs)
requires a separate build feature. The live edit additionally requires
`SPACEWARS_PLANT_CUT=1` for the two-seat seed 42 match.

The [transfer tests](../../scenarios/spacewars/src/surface_sortie/grass/tests/transfer.rs)
follow light on spinning soil with and without camera reads, check
deposition for both grain shapes and repeat excavation on a fragment.
Removing both full rows from a mature Orbit bed leaves all 21 tissues
unattached. Four minutes later all 21 have retired. The remaining
terrain hash stays unchanged and the clippings have no root income.
The same suite covers a clipping resting on fertile soil without rooting.
The [sun tests](../../scenarios/spacewars/src/surface_sortie/grass/tests/sunlight.rs)
cover night recovery, sustained local shadow, an eclipse, a hole through
terrain, invalid sources and exhausted geometry budgets.

[Combat tests](../../scenarios/spacewars/src/surface_sortie/grass/tests/damage_tests.rs)
cover walking, landing, a commanded tank, paid regrowth, laser and shell
pass-through, solid blockers and one terrain cut per hit. Pausing and
drawing between shell steps leaves the trajectory, charged tissue and
hard hit identical to uninterrupted play. At the tissue limit, cloning
with all three cuts pending preserves the result in dirt Off, Round and
Angular. Both sides account for every occupied, loose and removed cell.

An additional seed 7 test keeps the identical soil under both games,
removing just the tissue runtime from one clone. Both seats thrust,
brake, fire shells and use their lasers. All 1,200 steps give the same
ships, planets, debris and hard hits. Grass advances 20 times. This
control isolates biology from the material change in the real Off/On pair.

## Run the checks

```sh
out=$(mktemp -d)
cargo test --locked --profile ci -p scenario-spacewars --features terrain-recovery,plant-qualification --lib surface_sortie::grass
SPACEWARS_GRASS_ARTIFACTS="$out/frames" cargo test --locked --profile ci -p engine-client --features plant-qualification --bin engine-client -- planetary_grass_visual_tests
xvfb-run -a -s "-screen 0 1280x1024x24" cargo test --locked --profile ci -p engine-client --test ui_control_functional -- --ignored --test-threads=1 normal_spacewars_new_worlds_rematches_and_relaunch_preserve_settings autostart_bot_matches_use_match_results_repeat_fresh_worlds_and_preserve_humans
python3 -B -m unittest tools.tests.test_plant_qualification
```

The [menu tests](../../crates/engine-client/src/ui_render_tests.rs)
exercise pointer and keyboard selection. The [functional tests](../../crates/engine-client/tests/ui_control_functional/spacewars_match.rs)
take the directional controller path through Play, pause, restart,
new match and relaunch. [Unattended rounds](../../crates/engine-client/tests/ui_control_functional/autostart.rs)
start with fresh planting hashes. The [host tests](../../crates/engine-client/src/host.rs)
change a pending preference, continue playing and rebuild both ways.

The [client test](../../crates/engine-client/src/planetary_grass_visual_tests.rs)
follows an intact root beside the cut. Compare `cut-1800-0.png` with
`cut-1801-0.png` and `cut-1920-0.png`. It checks immediate and retained
geometry at 800×480 and 1024×768. These are close-ups. The split-screen
match keeps the ordinary player cameras, which can face away from a bed.

## Displayed measurements

The desktop and ARM binaries came from commit
`29a8c7a2ae1381eff7eeb9b903404384c8d4e11d`, tree
`28966a506ed8c325d5ea37e63ba0610324efd96d`. The rebase onto #1171
produced the identical tree at `7eb0de45`. Desktop SHA-256 prefixes
are `f8064d081a62d7c2` (client) and `1b8cfc459acf6cbd` (CLI).
The Pi client uses the Yocto cross toolchain with `pi-kiosk-gpu`,
`plant-qualification`, optimization level 3, thin LTO, four codegen
units and debug information disabled on the final binary. Its SHA-256
prefix is `904b21f388675bd3`, with `20197eb078f47985` for the CLI.
The shipping client uses fat LTO and one codegen unit.

Build a fresh client and CLI with Rust 1.100.1. Use a separate process
and config directory for each run. The following example is for the
desktop cut. For the normal match use the matching TOML and seed 7
and omit `SPACEWARS_PLANT_CUT`.

```sh
cargo build --locked --profile ci -p engine-client --features engine-client/plant-qualification --bin engine-client -p spacewars-cli --bin spacewars-cli
python3 tools/atmosphere-presets.py --plants "$out/presets"
mkdir "$out/client"
cp "$out/presets/cut-on.toml" "$out/client/settings.toml"
export SPACEWARS_CONTROL_SOCKET="$out/control.sock"
SPACEWARS_AIR_PROFILE=1 SPACEWARS_PLANT_CUT=1 SPACEWARS_MATCH_SIMULATION_WORKER=1 \
  SLINT_BACKEND=winit-software target/ci/engine-client --config-dir "$out/client" \
  --fullscreen --renderer raster --raster-scale 1.0 --seed 42 --ignore-physical-controllers
```

Start Play and sample `target/ci/spacewars-cli --socket "$SPACEWARS_CONTROL_SOCKET" status`
once a second. For KMS use the [capture script](../../tools/match-live-capture.sh)
on a staged copy of the client, CLI and presets with `MATCH_CAPTURE_PRESET`
and `MATCH_CAPTURE_BACKEND` set. Select `worker` and pass the seed and
a wall timeout longer than the round. The script checks the live setting,
seed, renderer and damage. It restores the installed kiosk on exit.
The [summary tool](../../tools/match-live-summary.py) includes the
`plants` section with `--json`. Keep raw runs outside Git.

The [#194 method](https://github.com/aortez/space-wars/issues/194) uses
the same binaries and initial conditions for each pair. Compare the
medians of live FPS and UPS from step 120, excluding game over.
Timing columns use the **highest rolling p95** reported in those polls.
Windows overlap. The frame interval includes time outside the callback.
The plant timers are cumulative CPU-side wall times. Tracking precedes
terrain work. Preparation reconciles supports and sets up damage.
Advance includes failure application, pose updates and the once-per-second
light and physiology work. Light is nested in advance. Drawing measures
scene construction per view. Worker physics, weapon queries, rasterization
and GPU execution are outside those plant timers.

### Results

The desktop used an 800×600 software raster under Xvfb. Its FPS counts
submissions. Other builds ran during the first pair. The Pi 4 Picade
ran at 1024×768 and the Pi 5 HyperPixel at 800×480 with 90° rotation.
Both used the ondemand governor, a 60 Hz target, two panes, the normal
simulation worker and the retained GPU path (`linuxkms-femtovg`).
`Cut SW` used `linuxkms-software` for a recovery check. Logs and
traces are retained locally under `grass-qual-rLPV8Tr6/results`.

Each pair reads **Off / On**. Times are in milliseconds. Each full
match reached 36,000 steps. The Pis ran On first for the match and Off
first for Cut A. The desktop reversed both orders. Opening repeats
the first 35 wall seconds of the match, and Cut B repeats the full
60-second cut. Both repeats reverse the initial run order and omit
in-play screenshots (`MATCH_CAPTURE_SNAPSHOTS=0`). Each host also
ran the 35-second opening with the key omitted.

| Device | Run | FPS | UPS | Interval | Simulation | Peak bodies | Peak loose cells |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Desktop | Match | 59.5 / 59.6 | 60.2 / 60.3 | 21.49 / 17.60 | 11.81 / 5.68 | 93 / 103 | 61 / 83 |
| Desktop | Cut A | 58.2 / 59.5 | 60.0 / 60.1 | 25.58 / 17.18 | 3.64 / 1.49 | 11 / 11 | 0 / 0 |
| Desktop | Cut B | 60.4 / 60.3 | 60.4 / 60.4 | 16.80 / 16.79 | 0.55 / 0.82 | 11 / 11 | 0 / 0 |
| Desktop | Opening | 60.0 / 59.5 | 60.0 / 60.2 | 16.82 / 16.89 | 0.58 / 2.16 | 10 / 10 | 0 / 0 |
| Pi 4 | Match | 59.0 / 56.1 | 60.0 / 60.0 | 29.54 / 27.68 | 31.90 / 33.98 | 93 / 96 | 61 / 76 |
| Pi 4 | Cut A | 60.0 / 60.0 | 60.0 / 60.0 | 17.40 / 25.06 | 4.00 / 5.14 | 11 / 11 | 0 / 0 |
| Pi 4 | Cut B | 60.0 / 60.0 | 60.0 / 60.0 | 17.26 / 17.13 | 4.22 / 4.97 | 11 / 11 | 0 / 0 |
| Pi 4 | Opening | 60.0 / 60.0 | 60.0 / 60.0 | 16.86 / 16.85 | 3.67 / 4.59 | 10 / 10 | 0 / 0 |
| Pi 4 | Cut SW | 35.9 / 36.1 | 59.8 / 59.9 | 31.29 / 31.32 | 2.92 / 3.69 | 11 / 11 | 0 / 0 |
| Pi 5 | Match | 60.1 / 60.1 | 60.1 / 60.1 | 18.28 / 16.81 | 14.17 / 14.32 | 93 / 103 | 61 / 83 |
| Pi 5 | Cut A | 60.1 / 60.1 | 60.1 / 60.1 | 16.71 / 16.76 | 1.33 / 1.68 | 11 / 11 | 0 / 0 |
| Pi 5 | Cut B | 60.1 / 59.8 | 60.1 / 60.1 | 16.71 / 16.74 | 1.25 / 1.73 | 11 / 11 | 0 / 0 |
| Pi 5 | Opening | 60.2 / 60.3 | 60.2 / 60.3 | 16.77 / 16.80 | 1.02 / 1.28 | 10 / 10 | 0 / 0 |
| Pi 5 | Cut SW | 60.1 / 60.1 | 60.1 / 60.1 | 16.70 / 16.83 | 1.14 / 1.37 | 11 / 11 | 0 / 0 |

All three missing-key runs reported Off. No Off run exposed a plant
clock, planting hash, light batch or draw counter. Every planted match
used the same hash for its seed on all three hosts. Seed 7 reached
42 tissues, retired 21 and finished with 21 still present. Its 600 light
batches sampled at most 14 shoots each, with peaks of 3,066 collider
records and 392 footprint tests across the rays of one batch. Seed 42
had 60 batches and retained all 42 tissue slots through the cut. The
growth policy declined 36,110 candidates in each long round and 2,386
in each planted cut. Across the captures there were no
reported stale supports, rejected light batches, rejected contact
searches or rejected visibility rays.

A full match with Plants Off had zero detached terrain fragments.
The planted run peaked at one. All cuts produced one fragment with or
without grass. The bots reached different positions and ownership
outcomes. At time limit, each Off match split the three planets 1–2,
while all three On matches ended 3–0. Use the fixed-input cut to compare
like play. In the long Pi 4 match the two settings both ran at 58 FPS
in the first 150 seconds. In the last 150 seconds the medians were
60.0 Off and 49.9 On. Physics continued at 60 updates per second.

### Where the time went

These are the highest rolling p95 values in milliseconds, except for
the last column, which uses traced KMS flips. Bot work includes sensing,
planning and decisions. The other world work column includes terrain
preparation. Peaks can occur at different times.

| Device | Run | Callback | Physics | Other world work | Bot work | Flips at next refresh (%) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Desktop | Match | 6.88 / 4.34 | 1.58 / 0.96 | 0.66 / 0.20 | 11.14 / 5.08 | — |
| Desktop | Cut B | 5.09 / 4.40 | 0.25 / 0.22 | 0.17 / 0.16 | — | — |
| Pi 4 | Match | 1.10 / 1.02 | 6.36 / 6.93 | 1.81 / 1.65 | 29.15 / 30.36 | 97.14 / 89.27 |
| Pi 4 | Cut B | 0.49 / 0.51 | 1.27 / 1.37 | 1.13 / 1.15 | — | 99.40 / 99.41 |
| Pi 4 | Cut SW | 17.40 / 17.80 | 0.91 / 0.88 | 0.76 / 0.74 | — | — |
| Pi 5 | Match | 0.40 / 0.48 | 1.93 / 2.31 | 0.60 / 0.58 | 12.90 / 12.94 | 99.83 / 99.86 |
| Pi 5 | Cut B | 0.20 / 0.23 | 0.43 / 0.42 | 0.36 / 0.35 | — | 99.72 / 99.76 |
| Pi 5 | Cut SW | 4.94 / 4.95 | 0.40 / 0.34 | 0.32 / 0.28 | — | — |

Direct plant costs below are in **microseconds**. The first three
columns average across all simulation steps. The last column is the
single slowest combined track, prepare and advance sample.

| Device | Run | Track | Prepare | Advance | Light per batch | Draw per view | Peak step |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Desktop | Match | 6.0 | 71.1 | 29.9 | 422.9 | 5.1 | 2902.7 |
| Desktop | Cut B | 5.2 | 76.3 | 28.3 | 371.1 | 5.3 | 998.0 |
| Pi 4 | Match | 34.8 | 290.6 | 190.5 | 2694.7 | 34.7 | 16834.8 |
| Pi 4 | Cut B | 31.2 | 299.2 | 219.7 | 3251.5 | 40.7 | 7561.6 |
| Pi 4 | Cut SW | 47.2 | 256.8 | 161.1 | 2385.1 | 34.4 | 9985.5 |
| Pi 5 | Match | 12.6 | 117.4 | 75.8 | 1204.0 | 10.6 | 3265.2 |
| Pi 5 | Cut B | 10.4 | 119.2 | 64.9 | 1038.8 | 9.8 | 2855.0 |
| Pi 5 | Cut SW | 34.3 | 99.9 | 57.0 | 979.5 | 9.8 | 2187.6 |

The Pi 4 averaged 0.516 ms of measured plant work per step in the full
match. Its peak was 16.835 ms including a 15.223 ms light pass.
That peak exceeds one frame budget by itself. The longest rolling
frame interval p95 occurred earlier, at step 17,196, when the plant
peak so far was 6.697 ms. The busiest bot windows exceeded 29 ms in
both settings. A single Off/On bot pair cannot separate the cost of
grass from the different fights, debris and cameras. On the Pi 4, eight
of the nine Cut A flip intervals of about 50 ms or more coincided with
screenshot polls. Without those pictures, the maximum gap fell from
116.7 ms to 33.3 ms for both settings. Cut B held 60 FPS and more
than 99% of traced flips landed on the next refresh in both cases.
Keep the late-match GPU timing difference visible in [#194](https://github.com/aortez/space-wars/issues/194).
Replaying the same late scene would be the useful next comparison.

Across all 22 Pi runs the voltage alarm read zero. The Pi 4 ranged from
64.3 to 72.1 °C and the Pi 5 from 45.2 to 50.7 °C. Peak sampled resident
memory was 120.2 and 123.8 MiB respectively. Firmware throttle flags
were unavailable. At about 36 FPS on the Pi 4, software rendering
remains a recovery path. The installed client and settings hashes
matched their pre-run values on both kiosks. Both returned to Clock.

## Clipping recovery (#352)

On December 28, 2026, the qualification build from `db4e285c388a` ran a
two-seat material match with seed 42, Angular dirt, Mild climate, water,
atmospheres and normal stars. Wind, storms and asteroids were off. Both
human seats stayed idle with 320 m views. The planted layout hash was
`a166eb49fb6a0b44`. Each run removed just cell (92, 2) on planet index 2
at the first terrain boundary. The controller queues the same edit with
Plants off. It supplies no launch speed, soil or plant resources.

The root and blade fell onto (89, 2). After 0.5 seconds on that moving
surface and one second of growth, the original component paid six units
each of nutrients, water and energy for a size-two root at (89, 3).
At step 120, the original root had been touching for half the preceding
second and received an offer of eight nutrient units out of a possible
sixteen. At step 180, its new root existed and the loose copy was gone.
Every displayed On run reported one recovery, zero stale supports and
zero rejected light batches. Each GPU match ended with 42 tissues.

The [match tests](../../scenarios/spacewars/src/surface_sortie/grass/tests/recovery.rs)
also split the bank at step 155. The attempt continued in fragment-local
cell (2, 1) and committed at step 180 without changing the fragment's
motion. Releasing the proposed root cell as Round or Angular dirt at
step 125 stopped growth. Both deposits had to settle again. A lone
runner with ten units of each reserve paid for its first root. A runner
short of water or energy could not, even on the same soil.

### Replaying the cut

Generate the `recovery-off` and `recovery-on` presets in a fresh directory
outside the checkout with `python3 tools/atmosphere-presets.py --plants "$out"`.
Build the client with `plant-qualification` and start Spacewars from
the launcher with seed 42, the matching settings and
`SPACEWARS_PLANT_CUT=recovery`. This diagnostic is excluded from normal
builds. The [kiosk capture script](../../tools/match-live-capture.sh)
sets it for both recovery presets. Check `air_removed_cells`,
`plant_rooting`, `plant_recovered` and `plant_clippings` in status.
For a close-up in the two player camera paths, use an external output folder.

```sh
SPACEWARS_RECOVERY_FRAMES="$out/frames" cargo test --locked --profile ci \
  -p engine-client --features plant-qualification --bin engine-client \
  -- recovering_clipping_keeps_one_pose
```

### Displayed results

The desktop used the CI profile on private 1280 × 720 X11 displays
for 20 seconds per backend. The aarch64 client used Rust 1.100.1,
the release profile, thin LTO and four codegen units for the client.
Both Pi screens ran the GPU pair for the full 60-second match and
the software pair for 30 seconds each. All runs used the simulation
worker. These short runs exercise one recovery in an idle match.
They do not measure sustained combat or isolate the cost of rooting
from the rest of the Plants option.

Each entry is the median of live status samples from step 120 onward,
excluding game over. Simulation is the worker's mean mission time per
update. Preparation is the host's mean preparation time per frame,
including raster work on the software path. Render CPU is the KMS
renderer's mean CPU time. Frame p95 is the median of the host's
rolling 95th-percentile frame intervals. All times are milliseconds.
The worker and display run concurrently.

| Display | Plants | Simulation | Preparation | Render CPU | Frame p95 | FPS | Updates/s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Desktop software | On | 0.46 | 3.24 | — | 16.74 | 60.2 | 60.2 |
| Desktop FemtoVG | On | 0.70 | 4.77 | — | 16.72 | 59.4 | 59.9 |
| Pi 4 Picade GPU | Off | 2.03 | 0.24 | 10.07 | 16.79 | 60.0 | 60.0 |
| Pi 4 Picade GPU | On | 2.87 | 0.34 | 10.63 | 16.79 | 59.0 | 60.0 |
| Pi 5 HyperPixel GPU | Off | 0.71 | 0.10 | 1.47 | 16.68 | 60.1 | 60.1 |
| Pi 5 HyperPixel GPU | On | 1.02 | 0.14 | 1.68 | 16.69 | 60.1 | 60.1 |
| Pi 4 Picade software | Off | 1.61 | 15.88 | 11.79 | 30.04 | 35.6 | 59.9 |
| Pi 4 Picade software | On | 2.30 | 15.95 | 11.65 | 29.65 | 35.8 | 59.9 |
| Pi 5 HyperPixel software | Off | 0.62 | 3.45 | 6.69 | 16.68 | 60.1 | 60.1 |
| Pi 5 HyperPixel software | On | 0.88 | 3.49 | 6.78 | 16.67 | 60.1 | 60.1 |

For all plants together, tracking, preparation and advancement averaged
0.688 ms per simulation step on Pi 4 GPU and 0.248 ms on Pi 5 GPU.
The largest individual plant steps took 13.19 and 2.88 ms respectively.
Plant drawing averaged 0.128 and 0.034 ms per view. Pi 4 software
rendering remained near 36 FPS on both sides while simulation kept pace.
