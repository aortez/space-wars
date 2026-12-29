# Scorched Earth grass in combat and after the last shot

The [ordinary duel](../scorched-earth.md#living-hills-in-ordinary-duels-312)
keeps running after a result. On seed 19, look just left of the orange tank.
Six shoots become two after a blast. The roots survive and pay for two
new shoots after the win. The wheel tracks on the left stay bare longer.
All three frames come from one uninterrupted desktop game.

| 16 s · before the blast | 23 s · Tank 1 wins | 27 s · two new shoots |
| --- | --- | --- |
| ![Six shoots on the middle hill](../screenshots/scorched-earth/grass-16.png) | ![The wreck beside two remaining shoots](../screenshots/scorched-earth/grass-23.png) | ![Four shoots beside the same wreck](../screenshots/scorched-earth/grass-27.png) |

## Fixed cases for #313

Client and simulation source `006def9beb69649138aaf8500e269df09706dfb9`.
The [placement and endurance tests](../../scenarios/scorched-earth/src/grass/tests/qualification.rs)
pin the founding cells below in both Angular and Round dirt. The two rejection
columns count skipped candidates before the three successful placements.

| Seed | Left, middle and right cells | No shelf | Tank clearance | Use |
| --- | --- | ---: | ---: | --- |
| 19 | (57,45) (115,59) (183,45) | 16 | 0 | CPU win, crushing, blast and recovery |
| 91 | (50,48) (109,62) (182,44) | 17 | 6 | CPU draw, moving dirt and detached tissue |
| 309 | (29,44) (105,61) (179,50) | 0 | 0 | Manual fire, shade, transfers and loss of the last root |

* The 193 × 129 field uses 0.5 m cells and the ordinary tanks and gravity.
  The [hill search](../../scenarios/scorched-earth/src/grass.rs) uses seed XOR
  `0x5343475241535301`. It skips five columns at either end of each third
  and visits at most 163 columns. Each site needs three adjacent dirt cells,
  clear space above and one open side. Keep 4 m horizontally from hull centers
  and 3 m from muzzles. A failed search leaves that third empty.
* [Grass policy](../../crates/engine-core/src/plants/grass.rs)
  `0x6772617373000002`, traits 2, physiology 3. Each of three patches starts
  at age zero with three size-two roots, three size-two shoots and two
  size-one runners. Each tissue has 100 health and six units of each resource
  per size. That gives 84 per patch and 252 across the field.
* Each 60 Hz step advances the world once. Every 60 steps, supported roots
  offer eight nutrients and eight water per size. Shoots earn up to eight
  energy per size in steady overhead sun (1,000 full, 250 local threshold).
  Root and runner upkeep is (1,1,1) per size, shoot upkeep (1,2,2), in
  nutrient, water and energy order. Capacity per size is 20, 10 and 20 of
  each for roots, runners and shoots respectively. Shade or shortage has
  60 seconds of grace, then costs one health per second.
* A patch can propose one action each second even when split across supports.
  A root, runner or shoot costs six, two or four of each resource respectively.
  Development costs ten of each per size. Spread is four cells per axis.
  The field allows three intents and 64 tissues including detached and dead
  pieces, with a size ceiling of 16. Attachments, poses, motion records and
  clipping groups each fit within that count. A flying group gets at most two
  sweeps per step. Clippings cannot root on landing. Cleanup retires dead
  tissue after five seconds and leaves the supporting dirt in place.
* One fresh light batch per second covers at most 64 tissue footprints and
  64 shoot rays. Terrain visibility admits up to 2,048 colliders and 131,072
  shape and vertex operations. The [damage pass](../../crates/engine-rapier/src/grass/damage.rs)
  allows 512 contact records and 65,536 visibility visits per step.
  The duel limits loose grains to 192, moving terrain fragments to 64 and
  shells to eight (four per cannon, eight clearance steps, 600-step life).
  Each blast has a 2.5 m radius. Flashes expire after 22 steps.
  Shot history holds 64 entries.

## Behavior and accounting

The manual check on seed 309 lowers aim for 42 ticks, raises power for 20
and fires at 16 s. Stock and reference wheels have a 0.65 m radius and
torque/damping settings of 300/240 and 90/80. With either tuning in both
dirt shapes, the shell cuts grass and the blast does damage. Its age, path,
first solid hit, absorbed energy and terrain audit match a bare replay.

The [combat cases](../../scenarios/scorched-earth/src/grass/tests/combat.rs)
cover shielding, simultaneous fire, crushing, a refused crater and a patch
that loses its last root and stays dead. [Transfer cases](../../scenarios/scorched-earth/src/grass/tests/transfers.rs)
follow stores and connections through repeated splits at the cap, moving
slabs, exposed roots, loose grains, blocked and successful deposits, refused
edits and the last clipping's cleanup. [Shade cases](../../scenarios/scorched-earth/src/grass/tests.rs)
move a tank or cover over living shoots. [Duel cases](../../scenarios/scorched-earth/src/grass/tests/duel.rs)
exercise a late draw on seed 63, pause, zero time, replay, rebuilds, controls
that keep the field and trips to the labs. A [single collision](../../scenarios/scorched-earth/src/armor/contacts/tests.rs)
destroys both nearly depleted tanks in one step. Ten more seconds of growth
follow with both guns silent. These targeted tests deliberately arrange
conditions that a single CPU game may never reach.

Two untouched Angular games ran for ten simulated minutes apiece after
**Demo** and **Reset**. Each made 36,000 physics steps, 600 light batches
and 600 biological updates. Firing stopped at the first result. Each of
eight subsequent resets reproduced the fresh state hash.

| Result or high-water mark | Seed 19 | Seed 91 |
| --- | ---: | ---: |
| First result tick / shots retained | 1,351 / 9 | 1,935 / 13 |
| Seconds at 64 tissues / tissues retired | 566 / 38 | 547 / 47 |
| Peak bodies / loose grains / fragments | 104 / 97 / 0 | 100 / 92 / 1 |
| Final bodies / loose grains / tissues | 35 / 28 / 64 | 37 / 29 / 64 |
| Peak clippings / connections severed over run | 0 / 0 | 4 / 26 |
| Peak contact visits / footprint tests / visibility visits per step | 60 / 192 / 12,880 | 61 / 203 / 4,962 |
| Total light rays / mechanical tissue failures | 7,493 / 12 | 4,635 / 21 |

At every simulated second, starting stores plus intake equaled final stores,
upkeep, growth and all losses combined. Triples below use the same resource
order as above. Transfer loss was zero in both games.

| Ledger over 600 s | Seed 19 | Seed 91 |
| --- | --- | --- |
| Intake | 242896, 242896, 166976 | 255008, 255008, 103224 |
| Upkeep | 66360, 87241, 80681 | 61204, 74108, 68323 |
| Growth | 545, 545, 545 | 454, 454, 454 |
| Biological loss including overflow | 174028, 153197, 83899 | 191463, 178597, 32719 |
| Mechanical loss | 271, 263, 201 | 425, 411, 290 |
| Final stores | 1944, 1902, 1902 | 1714, 1690, 1690 |

## Running client, December 28–29, 2026

Seed 19, ordinary Angular hills, collapse off, stock wheels, reactive CPUs,
direct simulation and 1× raster. The bare control sets
`SPACEWARS_SCORCHED_TRIAL=bare`. Each new client takes a manual shot,
enables Demo and restarts from Pause to synchronize both tanks. After timing,
two paused samples a second apart must match and Resume must advance the game.
Inputs came through the controller API with physical controllers disabled.

For each backend the order was bare, grass, grass, bare. Following
[#194](https://github.com/aortez/space-wars/issues/194), the measurements
pair simulation and display counters in the same client. Status polls about
one second apart cover combat at 4–20 simulated seconds and aftermath at
32–50. No screenshots or render traces during these windows. Each phase
uses differences of cumulative elapsed time divided by elapsed ticks.
Rates and p95s average two runs' medians of rolling windows. Maxima are
the worst observed across both runs.

Combat peaked at 104 bodies, 117 colliders and 97 loose grains. Grass grew
from 36 sampled tissues to 64. Both controls ended with nine impacts, 55–0
health, 35 bodies, 48 colliders, 28 loose grains, 213 deposits, no moving
fragment and no rejected blast. Every planted aftermath sample had 64
tissues after five crush and seven blast losses. The 64 include all tissue
types, so a full field can still have bare patches.

### Desktop

The CI build ran on a private Xvfb display at 800 × 480 for 53–55 s per run.
Winit FemtoVG and software both submitted about 62 frames/s with roughly
60 simulation updates/s. These are submissions on a build workstation.
The Pi tables use completed display flips. The landscape capture above uses
1280 × 720. A Round game at 800 × 1280 also kept both tanks and controls in view.

| Desktop backend | Combat ms/tick, bare → grass | Aftermath ms/tick, bare → grass | Planted combat / aftermath host p95, ms |
| --- | ---: | ---: | ---: |
| FemtoVG | 0.467 → 0.541 | 0.400 → 0.469 | 16.73 / 16.70 |
| Software | 0.407 → 0.531 | 0.377 → 0.475 | 16.70 / 16.68 |

### Pi displays

Temporary aarch64 kiosk build, Rust 1.100.1, release with
`engine-client/pi-kiosk-gpu` and default features disabled. The client
used thin LTO, four codegen units and no debug info. The Pi 4 Model B
Picade ran at 1024 × 768 and the Pi 5 Model B HyperPixel at 800 × 480,
both with the ondemand governor. Each GPU capture ran for about 56 seconds
and each software capture for about 60 seconds.

The [Picade during a Round duel](../screenshots/scorched-earth/grass-picade-round.png)
shows both shells in flight. Both displays finished this separate control
check with 11 shots, a 53–0 win and 64 tissues. The
[HyperPixel after an Angular duel](../screenshots/scorched-earth/grass-hyperpixel-angular.png)
shows the outcome used in the table.

| Display and phase | Completed frames/s, bare → grass | Updates/s with grass | Host interval p95 / max with grass, ms | Update ms/tick, bare → grass |
| --- | ---: | ---: | ---: | ---: |
| Pi 4 GPU, combat | 60.02 → 60.02 | 60.0 | 16.78 / 25.58 | 1.726 → 2.083 |
| Pi 4 GPU, aftermath | 60.03 → 60.03 | 60.0 | 16.76 / 33.30 | 1.567 → 1.995 |
| Pi 5 GPU, combat | 60.06 → 60.07 | 60.1 | 16.68 / 17.07 | 0.779 → 0.937 |
| Pi 5 GPU, aftermath | 60.07 → 60.07 | 60.1 | 16.68 / 17.08 | 0.671 → 0.838 |
| Pi 4 software, combat | 45.16 → 43.90 | 59.9 | 25.77 / 34.19 | 1.503 → 1.839 |
| Pi 4 software, aftermath | 51.21 → 49.72 | 60.0 | 22.82 / 27.86 | 1.249 → 1.622 |
| Pi 5 software, combat | 60.06 → 60.06 | 60.1 | 16.67 / 17.06 | 0.637 → 0.765 |
| Pi 5 software, aftermath | 60.06 → 60.06 | 60.1 | 16.67 / 17.61 | 0.535 → 0.680 |

The Pi 4 software path missed the 16.67 ms display budget even on bare
hills. With grass in combat it spent 5.33 ms preparing the scene and
13.50 ms of CPU time rendering. Its slowest rolling window showed 40.7
flips/s and the host averaged up to 1.44 updates per callback to keep up.
The GPU path stayed within 1.02 updates per callback on both boards.

Separate 55 s planted GPU traces captured display completion timestamps.
The Pi 4 missed one refresh in 33 of 2,577 intervals (16.67 ms p95,
33.33 ms maximum). All 2,865 Pi 5 intervals reached the next refresh
(16.65 ms p95, 16.66 ms maximum). These counts cover only consecutive
completions within each trace, excluding gaps while collecting a new trace.

Planted GPU clients grew from about 64 MiB resident to at most 71.3 MiB.
Software peaked at 58.7 MiB on Pi 4 and 56.8 MiB on Pi 5. From second 32
to the last poll, resident memory was flat or lower in each planted run.
Maximum sampled temperatures were 68.2 °C and 50.2 °C respectively. No
voltage alarm or flip read error appeared in the paired captures.
After all ten runs on each display, Clock resumed, the installed client
and settings matched their initial checksums and the service overrides
and restart counts matched their initial values.

The main plant costs were updating positions each step and checking tank
loads. Biology runs once per second and includes light. The table gives
inclusive timings for planted GPU runs. World steps include the solver and
continuous collision detection (CCD). Times are in ms per tick except the
last column, which is ms per biological update.

| Display and phase | World step / solver / CCD | Terrain settling | Contact pricing / grass loads | Grass motion | Biology / light |
| --- | ---: | ---: | ---: | ---: | ---: |
| Pi 4 combat | 1.172 / 0.631 / 0.073 | 0.353 | 0.115 / 0.108 | 0.214 | 2.25 / 0.99 |
| Pi 4 aftermath | 1.042 / 0.604 / 0.041 | 0.444 | 0.119 / 0.115 | 0.276 | 2.89 / 1.01 |
| Pi 5 combat | 0.547 / 0.290 / 0.030 | 0.153 | 0.043 / 0.041 | 0.091 | 0.92 / 0.38 |
| Pi 5 aftermath | 0.467 / 0.266 / 0.017 | 0.163 | 0.043 / 0.041 | 0.117 | 1.06 / 0.36 |

On both GPUs, combat weapon proximity and visibility together took under
0.004 ms/tick, transfer under 0.014 and bot aim under 0.002 ms/call.
For Pi 4 and Pi 5 respectively, combat scene construction averaged 1.14
and 0.38 ms, preparation 0.94 and 0.31 ms, and rendering 7.58 and 2.82 ms
of CPU time. The slowest observed combat update took 10.75 and 4.31 ms.
These measurements cover this duel and its damaged aftermath only.

## Repeat the checks

From the repository root, run the following. The first command includes
the two opt-in endurance games and prints their ledgers.

```sh
cargo test --locked --profile ci -p scenario-scorched-earth --lib -- \
  --include-ignored --show-output
cargo test --locked --profile ci -p engine-client --bin engine-client -- \
  scorched host::tests:: --test-threads=1
xvfb-run -a cargo test --locked --profile ci -p engine-client \
  --test ui_control_functional scorched_earth_launch_pause_restart_and_both_renderers \
  -- --ignored --nocapture
python3 -B -m unittest discover -s tools/tests -p 'test_scorched_grass_summary.py'
```

For an interactive run, use the [seed 19 walkthrough](../scorched-earth.md#living-hills-in-ordinary-duels-312).
On builds with [automatic rooting](scorched-grass-rooting.md), set
`SPACEWARS_SCORCHED_TRIAL=established` to reproduce this planted case.
The seed 19 capture presets select the original behavior for you.
Set `SPACEWARS_SCORCHED_PROFILE=1` to add `scorched_profile` to
`spacewars-cli status`. Pick `SLINT_BACKEND=winit-femtovg` or
`winit-software` before launch. Save numbered polls as `status-0.txt`,
`status-1.txt` and so on, starting just after **Demo** and **Reset**.

On an available Pi, stage matching executables `engine-client`,
`spacewars-cli` and [match-live-capture.sh](../../tools/match-live-capture.sh)
in a fresh, traversable `/tmp/spacewars-match-*` directory. Set `stage` to
that path. This command temporarily takes over the screen and restores
the kiosk on exit. Give each run a new name.

```sh
sudo -n systemd-run --wait --pipe --collect --property=RuntimeMaxSec=160s \
  -E MATCH_CAPTURE_POLL_SECS=1 -E MATCH_CAPTURE_UNTRACED=1 \
  -E MATCH_CAPTURE_SNAPSHOTS=0 -E MATCH_CAPTURE_PRESET=scorched-grass \
  -E MATCH_CAPTURE_BACKEND=linuxkms-femtovg -- \
  "$stage/match-live-capture.sh" "$stage" gpu-grass-1 direct 19 56
```

Use `scorched-bare` for the control, `linuxkms-software` with 60 seconds
for fallback and `MATCH_CAPTURE_UNTRACED=0` for a separate GPU trace.
The `scorched-round` control check changes dirt with the north button.
Keep that different fight out of the Angular summary.

Copy the run directories to the workstation. Run
`python3 tools/scorched-grass-summary.py /path/to/gpu-grass-1 /path/to/gpu-bare-1`
to get per-run pacing, costs, populations and trace intervals. The
[reader](../../tools/scorched-grass-summary.py) checks the outcome, damage,
terrain and step counts before comparing timings. Local evidence for this
run lives under `scorched-qual-MBmmlcUb/results/{desktop,picade,hyperpixel}`.
