# A grass runner takes root in a Scorched Earth crater

On seed **455**, a blast frees runner 35 from the middle patch. It falls to
the crater floor and grows a root while the tanks are still firing. The
[walkthrough](../scorched-earth.md#when-a-clipping-takes-root-353) uses a
CPU duel with seed dispersal disabled to isolate clipping recovery.

## What survives the blast

| Angular dirt | Runner 35 | Nutrients, water, energy |
| --- | --- | --- |
| 17 s | Attached to patch 2 at (122, 50) | 9, 9, 9 |
| 19 s | Loose, resting on (123, 46) | 8, 8, 8 |
| 20 s | Growing a root, still vulnerable | 7, 7, 7 |
| 21 s | Attached at (123, 46), new root at (123, 45) | 0, 0, 0 |
| 22 s | First intake through the new root | 3, 3, 0 |

These are the runner's own stores. The new root keeps a share of intake.
After upkeep, the runner paid six of each resource for a size-two root.
It kept its identity, health and position. Two other runners, 14 and 59,
landed almost on top of it. They stayed loose and could not buy the same
site. The green node of the successful runner stays visible over the amber
ones. On Round dirt the same runner rooted at (122, 46) at 20 s, one
second earlier, with one of each resource left across the pair.

**Taking root does not guarantee a new blade.** This fragment has no
photosynthetic tissue. A second experiment drops a connected runner and
shoot onto an empty shelf. In sunlight they can pay for the root and grow
further. An opaque cover over the same clipping prevents payment. Killing
the runner leaves a shoot that cannot establish. These cases run in play
and after a win. A runner with a single unit of each reserve runs out
during upkeep and eventually disappears.

This is an occasional event. A development search of seeds 0–619, once
per dirt shape, found five games with a purchase by 60 s or eleven seconds
after the result, whichever came first. Seed 455 was chosen because both
shapes worked. The search was for a reproducible example and ended before
the long aftermath.

## Contact, cost and continuity

The [host](../../scenarios/scorched-earth/src/grass/recovery.rs) uses
[the shared rule](../plants.md#contact-and-time) at 60 Hz. Each 0.5 m cell
allows 0.05 m drift and 0.1 m/s relative speed. Half a second of continuous
contact precedes a second of root growth. A glancing hit can slide past.
The contact and the proposed root tip follow the actual material through
terrain edits. The clipping can move with a cut slab, including rotation.
Losing either cell cancels progress. A single grain cannot provide two
adjacent cells, but can carry an existing root back into the hill.

Once per second, upkeep and light precede payment. One ready candidate
can use its patch's growth turn. When the established patch is also ready,
priority alternates. The three patches retain their three total turns per
second. A paid node gives the patch a local origin for further growth.
A second hit can sever it. Damage and resource loss still apply, and
breaking the new root never refunds its cost.

The [scenario tests](../../scenarios/scorched-earth/src/grass/tests/recovery.rs)
compare a real CPU impact with the same duel with recovery off. They also
branch the landed state into continuing play, a win and a draw before
payment. Pause clears driving input and freezes the field. Selecting a
tank, switching Demo or toggling CPU driving keeps the attempt. Copies
continue identically before and after payment. Reset rebuilds the
original plants and clears the contact history. The
[duel tests](../../scenarios/scorched-earth/src/grass/tests/duel.rs) cover
changes of shape, strength, aiming, collapse and repeated visits to labs.

## Ten simulated minutes per shape

Both duels ended in a draw. The guns stopped at the result and the
battlefield continued. Each run had 36,000 world steps, 36,000 contact
updates and 600 plant and light batches. Every second the resource audit
balanced initial stores plus intake against remaining stores, upkeep,
growth and losses. Each run bought one root. No plant batch, contact
or ray was rejected for lack of work capacity.

| Seed 455 | Angular | Round |
| --- | ---: | ---: |
| Result tick / shots | 2,583 / 17 | 2,901 / 19 |
| Peak clipping groups / points / material samples | 3 / 3 / 6 | 4 / 5 / 9 |
| Peak physics bodies / grains / moving slabs | 98 / 90 / 0 | 116 / 108 / 1 |
| Seconds sampled at 64 tissues | 160 | 156 |
| Final tissues / retired / loose groups | 54 / 54 / 0 | 49 / 56 / 0 |

The 64 slots include loose and dead tissue. One contact per tissue and
two material samples per contact bound the search. Only the current
attempts, current attachment offsets, count and most recent purchase are
kept. A full or occupied bed refuses a purchase without spending its cost
or evicting the occupant. Dead tissue retires after five seconds.

## Live checks, December 29, 2026

This follows the [first grass qualification](scorched-grass-qualification.md)
with a different question. Both sides start with the same 24 tissues.
The control uses `SPACEWARS_SCORCHED_TRIAL=established`. The comparison uses
`SPACEWARS_SCORCHED_TRIAL=rooting` for clipping recovery alone. The earlier
seed 19 capture presets still request the original behavior explicitly.
A fresh seed 19 desktop pair reproduced the 55–0 result, 28 loose grains
and 213 deposits with and without plants. The reader also accepted the
18 archived Angular runs from #313.

The desktop and Pi builds used source `aaecdbaa5d94`, identical game code
to `99091c0c814e6c59ba9a061d152e010e0971e4f4` after rebasing onto #1239.
Each fresh client took a manual shot, enabled Demo and restarted from Pause.
Each completed run ended with two matching paused samples and a successful resume.
The timing windows cover 4–16 seconds of combat, 16–26 seconds around the
release and purchase, then seconds 50–60 of the same duel, by which time
both tanks are wrecks. All times are simulated seconds since restart. The 17 impacts left both tanks at zero
health, 20 loose grains, 446 deposits, 26 blast losses and one direct
projectile loss in both treatments.

The desktop CI build ran in private Xvfb displays at 800 × 480. Both
Winit renderers submitted about 62 frames/s at roughly 60 updates/s.
Mean update time during the release window went from 0.343 to 0.477 ms
on FemtoVG and 0.449 to 0.487 ms on software. These single pairs ran
alongside other builds. The 60 Hz contact pass itself averaged 0.008 ms
per step on each renderer. The simulation timing includes the physics
step, and the biology timing includes light and payment.

The Round desktop run at 800 × 1280 showed the complete field, both
wrecks and the controls. The game kept its scale and centered the view.
A separate 1280 × 720 recording revealed that two loose runners could hide
the one that rooted. Drawing the owner in front fixed the overlap. A
regression test checks the three actual nodes and their draw order.

### Pi displays

The Pi 4 Picade ran at 1024 × 768 and the Pi 5 HyperPixel at 800 × 480.
Both used the direct simulation, raster scale 1, isolated settings and
temporary AArch64 release builds with Rust 1.100.1, the Yocto sysroot,
`pi-kiosk-gpu`, thin LTO and four client codegen units. The kiosk ran
FemtoVG and software in separate processes.

An initial GPU comparison on `cbece434311a` preceded the draw-order fix.
Each device ran control, recovery, recovery, control. In the release window,
mean update cost across the two runs per setting was 1.780 → 1.823 ms on
Pi 4 and 0.842 → 0.846 ms on Pi 5. The recovery runs' median completed flips
averaged 59.78/s and 60.07/s respectively. The simulation is identical
in the second build. The tables below use only the second build.

For the final build each Pi ran a GPU pair (control first) and a
software pair (recovery first). The untraced runs had no screenshots
during timing. Each row shows the control followed by recovery. Rates
are medians of rolling windows, using completed KMS flips for display
rate. The last two columns describe recovery alone. The interval columns
give the median window p95 and the worst reported maximum. Each update
cost divides the change in cumulative time by the corresponding tick
count. A single pair can show stalls or drift, but small differences
between runs include scheduling noise.

| Display and phase | Completed flips/s | Update ms/tick | Updates/s | Host interval p95 / max ms |
| --- | ---: | ---: | ---: | ---: |
| Pi 4 GPU, combat | 60.02 → 60.02 | 1.913 → 1.942 | 60.0 | 16.77 / 22.91 |
| Pi 4 GPU, release | 60.03 → 60.03 | 1.757 → 1.797 | 60.0 | 16.78 / 23.71 |
| Pi 4 GPU, aftermath | 60.03 → 60.03 | 1.460 → 1.541 | 60.0 | 16.79 / 18.56 |
| Pi 5 GPU, combat | 60.06 → 60.07 | 0.847 → 0.836 | 60.1 | 16.68 / 17.14 |
| Pi 5 GPU, release | 60.07 → 60.07 | 0.826 → 0.841 | 60.1 | 16.68 / 16.96 |
| Pi 5 GPU, aftermath | 60.07 → 60.07 | 0.622 → 0.648 | 60.1 | 16.68 / 16.75 |
| Pi 4 software, combat | 44.68 → 44.06 | 1.696 → 1.704 | 60.2 | 25.54 / 31.15 |
| Pi 4 software, release | 44.58 → 44.10 | 1.523 → 1.548 | 59.9 | 26.12 / 34.33 |
| Pi 4 software, aftermath | 50.67 → 49.94 | 1.172 → 1.224 | 59.9 | 22.65 / 27.01 |
| Pi 5 software, combat | 60.06 → 60.06 | 0.700 → 0.697 | 60.1 | 16.67 / 17.04 |
| Pi 5 software, release | 60.06 → 60.06 | 0.689 → 0.695 | 60.1 | 16.67 / 17.22 |
| Pi 5 software, aftermath | 60.06 → 60.06 | 0.507 → 0.517 | 60.1 | 16.67 / 16.69 |

**Where the time goes with recovery on.** World and contact costs are
milliseconds per 60 Hz update. Biology and its light pass are milliseconds
per one-second batch. The final column is median render CPU time per
frame. Timings overlap, so adding columns would double count work.

| Display and phase | World | Root contact | Biology / light | Render CPU |
| --- | ---: | ---: | ---: | ---: |
| Pi 4 GPU, combat | 1.095 | 0.002 | 2.50 / 1.27 | 7.65 |
| Pi 4 GPU, release | 0.967 | 0.030 | 2.26 / 0.85 | 8.93 |
| Pi 4 GPU, aftermath | 0.687 | 0.054 | 3.35 / 1.16 | 4.78 |
| Pi 5 GPU, combat | 0.485 | 0.001 | 1.00 / 0.47 | 3.03 |
| Pi 5 GPU, release | 0.480 | 0.012 | 0.96 / 0.35 | 3.44 |
| Pi 5 GPU, aftermath | 0.319 | 0.022 | 1.14 / 0.39 | 1.55 |
| Pi 4 software, combat | 0.958 | 0.002 | 2.02 / 1.01 | 13.59 |
| Pi 4 software, release | 0.835 | 0.028 | 2.06 / 0.83 | 13.70 |
| Pi 4 software, aftermath | 0.581 | 0.041 | 2.17 / 0.82 | 11.55 |
| Pi 5 software, combat | 0.395 | 0.001 | 0.82 / 0.41 | 7.64 |
| Pi 5 software, release | 0.387 | 0.010 | 0.87 / 0.35 | 7.68 |
| Pi 5 software, aftermath | 0.249 | 0.015 | 1.01 / 0.37 | 6.87 |

Both GPUs and the Pi 5 software backend delivered about 60 frames/s.
On Pi 4 software the control already ran below refresh. All three
windows stayed within one flip/s of the control and the simulation
held about 60 updates/s. During release, scene preparation and software
rendering took 5.39 and 13.70 ms per frame on that device. The contact
pass averaged 0.028 ms per step.

Both settings produced the same terrain and damage counts
in each pair. The final status of each recovery run still showed runner
35 on its purchased site, its root in contact with dirt and no stored
energy in the runner.

The separate Round checks on both Pis put runner 35 on (122, 46) at
20 seconds and ended in draws after 19 impacts. Both screens showed the
full battlefield and controls. Neither these visual checks nor the
separate GPU traces contributed to the timing tables.

With GPU tracing enabled, 100 of 3,042 measured intervals on the Pi 4
spanned two refreshes. The longest took 33.34 ms. All 3,344 measured
intervals on the Pi 5 spanned one refresh, with a maximum of 16.67 ms.
These are intervals inside individual trace buffers. There is no timing
inference across buffer boundaries. The near-60 medians above can hide
occasional missed refreshes on the Picade.

Both kiosks returned to Clock. Installed client and settings hashes, service
overrides and restart counts matched the original state. The temporary
builds were removed. No device was rebooted or updated.

## Repeat the checks

Run the [client and test commands](scorched-grass-qualification.md#repeat-the-checks)
from the first qualification. The opt-in tests now include ten minutes
on each shape of seed 455 as well. For a short simulation check, run

```sh
cargo test --locked --profile ci -p scenario-scorched-earth --lib grass::tests::recovery
```

For live inspection, set `SPACEWARS_SCORCHED_TRIAL=rooting` and
`SPACEWARS_SCORCHED_PROFILE=1` before launching seed 455. The
`scorched_grass.recovery` object in `spacewars-cli status`
lists the live attempts, physical settling time, growth time, tissue ID,
support and cell. Check `last` for the parent and root cell of the most recent
purchase. The established control omits the object.

On an available test display, use the same temporary staging and kiosk
restoration procedure as for #313. Use a fresh output name for each run.
This example takes over the screen for a little over a minute.

```sh
sudo -n systemd-run --wait --pipe --collect --property=RuntimeMaxSec=165s \
  -E MATCH_CAPTURE_POLL_SECS=1 -E MATCH_CAPTURE_UNTRACED=1 \
  -E MATCH_CAPTURE_SNAPSHOTS=0 -E MATCH_CAPTURE_PRESET=scorched-recover \
  -E MATCH_CAPTURE_BACKEND=linuxkms-femtovg -- \
  "$stage/match-live-capture.sh" "$stage" gpu-recover direct 455 65
```

Repeat with `scorched-established` as the control. For software select
`linuxkms-software` and use 66 seconds. Run `scorched-recover-round`
separately for the visual check. For a separate GPU flip trace, set
`MATCH_CAPTURE_UNTRACED=0`. Copy each run directory to the workstation.
Keep the recordings, status samples, device information and summaries
outside Git. Read the Angular pair with

```sh
python3 -B tools/scorched-grass-summary.py --seed 455 /path/to/gpu-established /path/to/gpu-recover
```

The [reader](../../tools/scorched-grass-summary.py) checks runner 35's landing
and purchase, impact counts, casualties, remaining terrain, work counts,
renderer selection and counter continuity. Without `--seed 455` it still
checks the original seed 19 comparison.
