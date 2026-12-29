# The last moss patch in a Scorched Earth duel

On [Angular hills with seed 19](../scorched-earth.md#the-last-patch-of-moss-318),
the teal tank rolls over the left patch. A shell destroys the middle one.
**Watch the right edge after the result.** At 23 seconds three cushions
remain. At 25 seconds the rightmost one grows a neighbor.

![Teal wins and four green cushions remain on the far right, visible beside the grass in a magnified view](../screenshots/scorched-earth/moss-after-the-win.png)

The three close-ups magnify parts of the same desktop frame five times.
The [Picade](../screenshots/scorched-earth/moss-picade-round.png) and
[HyperPixel](../screenshots/scorched-earth/moss-hyperpixel-angular.png)
screenshots show the full game at native resolution.

| Simulated time | What happened in the ordinary CPU duel |
| --- | --- |
| Start | Three grass patches and three pairs of moss. Each pair has 24 units each of nutrients, water and energy. |
| 9–10 s | The left mat dies under the wheels. A grass seed takes root near the middle ridge. |
| 17–18 s | The middle mat grows to four cushions. The blast kills all four. Two shoots on the original middle grass patch survive the hit. |
| 23 s | Teal wins 55–0. The right mat still has its original cushions 29 and 30 and their neighbor 57. |
| 25 s | Cushion 57 spends 20 of each resource from the connected mat to grow 77 at (188, 46). The original middle grass patch has grown two new shoots since the win. |

The three cushions had 67 of each resource available at the decision.
After intake, upkeep and growth the four held 49. The two dead mats
stayed gone. On **seed 455** both tanks died. The surviving right mat
grew from four to five cushions at 45 s. Neither result restarts the
plants or permits new shots.

## What changed in play

* Ordinary manual and CPU duels use the [same surface rules](../plants.md#moss-on-scorched-hills-316)
  as the enlarged trial. The 193 × 129 field has 0.5 m cells. A separate
  search tries up to 50 sites beside each grass patch. Seeds 0–2047 on
  each dirt shape placed all three pairs. Each shape needed 16,825
  candidate checks in total, at most 27 per duel. The `moss` report
  shows `target`, `skipped` and the reasons candidates failed.
* The initial field holds 252 units of each resource in grass and 72
  in moss. A cushion can take two nutrients and two water and earn up
  to two energy per second. Upkeep costs one of each. Light below 25
  counts as shade. After 60 seconds of shade or shortage, a cushion loses
  one health per second. A detached mat cannot grow grass roots.
* One light batch and one plant tick serve both species every 60 physics
  steps. Grass has three actions per second, including seed germination
  and clipping recovery. Moss has one opportunity every four seconds.
  There is room for two grass offspring and at most 24 moss tissues
  within the **same 64 tissues**. Dead and loose material counts too.
* [Seed 12](../scorched-earth.md#grass-seeds-under-fire) shows competition
  for space. A seed starts soaking on the right. Moss occupies its future
  shoot cell on the second reading. In the grass-only comparison the
  seed sprouts on the third reading.

The [duel tests](../../scenarios/scorched-earth/src/grass/tests/duel.rs)
check a win, a late shell turning a win into a draw, pause, replay,
selection, Demo and repeated trips through diagnostic scenes. They
compare plant identities, stores, supports and rendered frames. On
seed 54 a shaded field takes a hit and a living cushion rides a grain
beside its dead neighbors. A directed test on seed 21 lets the winning
tank coast into the moss. Reverse and fire inputs cannot drive it back
or start a new shot.

On seed 110, a manual shot at 22° and 36 m/s cut through the middle
pair. Both shapes and both suspension settings gave the same shell
trajectory and solid hit as the bare control. In a [separate split test](../../scenarios/scorched-earth/src/grass/tests/moss/ground_changes.rs),
a seedling was already present and all 64 slots were occupied. Releasing
the two supporting cells still worked on both shapes. Every plant kept
its identity and stores through both transfers. A mat deprived of its
support landed, exhausted its reserves and died without replanting.

## Ten minutes without rendering

Measured December 29, 2026. The clients used source tree
`54785a4660861a0e26633c025d8e5d2334357850` (build revision
`92a00d3be238`, identical to the tree at `7fe8f0b8` after #1247 merged).
Later changes added tests, capture tools and documentation.
The desktop used Rust 1.100.1, the Cargo `ci` profile and a Ryzen 7 9800X3D.
The [endurance test](../../scenarios/scorched-earth/src/grass/tests/qualification.rs)
ran each seed 19 case once, serially. The time column sums 36,000
instrumented simulation steps per case. Audits, inspection and resets
ran outside those timers.

| Dirt | Plants | Step time, total | Seconds at 64 | Peak moss | Peak neighbor checks | Light rays, total | Tissues retired |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Angular | Grass | 7.02 s | 562 | 0 | 0 | 7,927 | 40 |
| Angular | Both | 7.08 s | 550 | 11 | 44 | 10,073 | 66 |
| Round | Grass | 7.08 s | 564 | 0 | 0 | 7,234 | 25 |
| Round | Both | 7.10 s | 567 | 10 | 40 | 8,164 | 27 |

Each run ended at 64. Every second balanced beginning stores and intake
against remaining stores, upkeep, growth, overflow and losses, including
the seed in flight. The Angular mixed field finished with 1,885 nutrients,
1,852 water and 1,852 energy. Round finished with 1,633, 1,621 and 1,012.
All four had 600 biology and light updates. No light batch, contact or
visibility query was refused. Peak resident memory across the four runs
in one test process was 14.6 MiB.

Angular peaked at 104 bodies, 97 loose grains, 60 contact visits and
12,880 visibility visits per step. Round peaked at 79 bodies, 72 grains,
74 contact visits and 2,338 visibility visits. Peak footprint tests rose
from 192 to 232 on both shapes. The tests bound supports, poses, transfer
samples, clipping contacts and shot histories and repeat Reset eight
times per case. The destruction and detachment tests above exercise
paths that these four duels did not need.

## Running clients

Every client used direct simulation, reactive CPUs, stock wheels,
collapse off and 1× raster. The control sets
`SPACEWARS_SCORCHED_TRIAL=grass-only`. Both configurations keep seeds
and rooting. Each client fired a manual shot, enabled Demo and restarted
from Pause. Two paused reports after the run had to match. Resume had to
advance the duel.

Following [#313](scorched-grass-qualification.md#running-client-december-2829-2026),
status polls about a second apart cover combat at 4–20 simulated seconds
and aftermath at 32–50. Rates are medians of rolling windows. Simulation
cost is the difference in cumulative update time divided by elapsed ticks.
Paired runs exclude screenshots and display traces. In every Angular
comparison the same nine impacts left 28 loose grains, 213 deposits and
no rejected blast. The grass-only field lost 12 tissues to contact and
blast, the mixed field 17. Both filled all 64 slots in the aftermath.

### Desktop

Private Xvfb displays ran one 53 s pair each. Winit software ran at
800 × 480, grass first. Winit FemtoVG ran at 1024 × 768 with software GL,
mixed first. These are host submissions without a physical display.

| Backend | Phase | Update ms, grass → both | Mixed frames/s | Mixed updates/s |
| --- | --- | ---: | ---: | ---: |
| Software | Combat | 0.529 → 0.529 | 62.4 | 59.6 |
| Software | Aftermath | 0.483 → 0.489 | 62.4 | 60.3 |
| FemtoVG | Combat | 0.433 → 0.480 | 62.4 | 60.3 |
| FemtoVG | Aftermath | 0.402 → 0.541 | 62.3 | 60.0 |

Mixed client resident memory peaked at 83.6 MiB and 217.6 MiB respectively.
A separate Round duel and the client test checked both renderer paths.
The kiosk-size raster test compares each third of the field to the
same scene without moss. At 800 × 480 the low growth is a thin strip.
Use the [enlarged trial](../scorched-earth.md#grass-and-moss-trial-316)
to inspect individual cushions.

### Pi displays

Both Pis used the same stripped AArch64 release build with
`engine-client/pi-kiosk-gpu`. The client used thin LTO and four codegen
units. Both ran the ondemand governor. The Picade displayed 1024 × 768
on a Pi 4. The HyperPixel displayed 800 × 480 on a Pi 5.

On each Pi the 54 s FemtoVG runs went grass, mixed, mixed, grass.
The 56 s software runs went grass, mixed. GPU figures average two
runs' medians or costs. The maximum is the worst single interval.
Display rates count completed KMS flips. The last column gives the mixed
client's host callback intervals.

| Display | Phase | Flips/s, grass → both | Mixed updates/s | Update ms, grass → both | Mixed p95 / max ms |
| --- | --- | ---: | ---: | ---: | ---: |
| Pi 4 GPU | Combat | 60.02 → 60.02 | 60.0 | 2.157 → 2.164 | 16.85 / 27.07 |
| Pi 4 GPU | Aftermath | 60.03 → 60.03 | 60.0 | 2.039 → 2.015 | 16.77 / 33.55 |
| Pi 5 GPU | Combat | 60.07 → 60.07 | 60.1 | 0.936 → 0.948 | 16.68 / 17.79 |
| Pi 5 GPU | Aftermath | 60.07 → 60.07 | 60.1 | 0.849 → 0.845 | 16.68 / 17.22 |
| Pi 4 software | Combat | 43.70 → 43.56 | 59.8 | 1.861 → 1.864 | 26.29 / 33.77 |
| Pi 4 software | Aftermath | 49.52 → 49.20 | 60.0 | 1.620 → 1.618 | 23.01 / 27.40 |
| Pi 5 software | Combat | 60.06 → 60.06 | 60.1 | 0.770 → 0.777 | 16.67 / 17.10 |
| Pi 5 software | Aftermath | 60.06 → 60.06 | 60.1 | 0.680 → 0.679 | 16.67 / 17.14 |

The Pi 4 software fallback missed the 60 Hz display budget in both cases
even though the simulation kept pace. On the Pi 4 GPU, the once-per-second
biology update during combat rose from 2.41 to 2.80 ms. On the Pi 5 GPU
it rose from 0.97 to 1.13 ms. Those costs are included in update time.

The mixed GPU clients peaked at 71.9 MiB on Pi 4 and 71.8 MiB on Pi 5.
Resident memory stayed flat from second 32 through the last poll on
all four mixed GPU runs. Software peaked at 59.4 and 57.6 MiB respectively.
Both software runs ended within 0.04 MiB of the second 32 reading.
No voltage alarms or flip read errors appeared in these comparisons.

Separate 35 s runs on each display checked both dirt shapes. The HyperPixel
screenshot shows the first Angular shot and the three strips beside the
grass. The Picade screenshot shows two shells in flight over Round dirt.
The Round fight ended 53–0 with 11 impacts on each display. Six cushions
were alive at the last sample, compared with four on Angular dirt.

In a separate 54 s mixed GPU trace, 47 of 2,579 Pi 4 display intervals
spanned two refreshes. The longest was 33.33 ms. All 2,864 measured
Pi 5 intervals spanned one refresh, with a maximum of 16.66 ms. These
counts use consecutive completions within a trace buffer and exclude
time between buffers.

Both units returned to Clock unpaused. The installed client and settings
hashes, service overrides and restart counts matched their original values.
The temporary builds were removed. Neither unit was rebooted or updated.

## Repeat the comparison

Start with the [ordinary duel](../scorched-earth.md#living-hills-in-ordinary-duels-312).
For the headless test, run

```sh
cargo test --locked --profile ci -p scenario-scorched-earth --lib \
  grass::tests::qualification::ten_minutes_with_seeds_and_optional_moss \
  -- --ignored --exact --nocapture --test-threads=1
```

For live checks follow the [desktop and Pi capture steps](scorched-grass-qualification.md#repeat-the-checks).
Use a fresh name per run. Keep the same build, seed 19 and default Angular
dirt. For the Pi, select `MATCH_CAPTURE_PRESET=scorched-grass-only` or
`scorched-mixed` with a one-second poll. Set `MATCH_CAPTURE_UNTRACED=1`
and `MATCH_CAPTURE_SNAPSHOTS=0` for the paired timings. Use a separate
mixed run with `MATCH_CAPTURE_UNTRACED=0` for the GPU trace. For visual
checks, enable snapshots with `scorched-mixed` or `scorched-mixed-round`.
Keep Round outside the Angular timing comparison.

```sh
python3 -B tools/scorched-grass-summary.py --seed 19 /path/to/grass-only /path/to/mixed
```

The [reader](../../tools/scorched-grass-summary.py) checks the renderer,
plant modes, seedling, surviving patch before and after growth, damage,
terrain, outcome and work counts. Save status and trace files outside
the repository. Local evidence for this comparison is in
`scorched-duel-E3BAgNGG/results/{desktop,picade,hyperpixel}`.
