# The cost of breaking the pillar

In [Orbital Escape](orbital-escape.md) a shell breaks the support
under a 474.5-tonne slab over three simulation ticks. With
the new solver the first tick uses 15.03 ms of CPU time in a desktop
release build and 95.74 ms on a Raspberry Pi 4. At 60 Hz the whole
frame has 16.67 ms, including drawing. On the Pi these three ticks
alone take about 240 ms. Even the desktop has little room to spare.

## Where the time went

The original simulation repeatedly solved a large system of equations
for the supported rock. In a sampling run on the workstation, the
Cholesky factorization alone accounted for 87% of samples during the
blast and 90% during the release.

- Each cell can translate in two directions and rotate. The solver
  now groups those three unknowns in a block. Each row starts at its
  first connected cell, with room for the entries that elimination
  creates. Products still accumulate in the original order.
- A crack changes the stiffness at **both** ends of a connection.
  With the same cell width the solver compares ordered links,
  including their endpoints, orientation, stiffness and breaking
  cost. It reuses only the rows before the earliest affected cell.
  It recalculates gravity and stress. Unsupported pieces still have
  to detach before they can fall.
- Pressure crosses at most one row per integration step. The spring
  pass skips rows the disturbance cannot yet reach, accounting for
  both impact sources and any supported dust. The long wave still
  takes 96 steps. It folds the peak strain into the damage calculation
  every four steps, before filtering the 24 samples for display.

A supported hill now keeps its last successful factor. Snapshots share
it, and the hill drops it on release. For the 1,942 cells just after the
blast, the factor's blocks occupy about 5.2 MiB. The old band took
6.8 MiB during the solve. The old and new factors can coexist during
a rebuild, and snapshots can extend their lifetime.

## Timings

These are median milliseconds of simulation thread CPU time. Each
comparison uses the same build settings on both sides, with the
parked tank and seed 7. A dash means the baseline probe did not time
that event. No run includes rendering.

| Build | Blast, T65 | Second crack, T66 | Release, T67 |
| --- | ---: | ---: | ---: |
| Workstation, CI profile | 77.51 → 17.39 | — | 70.33 → 13.92 |
| Workstation, release, new solver only | 15.03 | 9.97 | 10.38 |
| Workstation, WebAssembly in Node | 65.39 → 22.11 | 54.79 → 13.71 | 55.65 → 14.47 |
| Raspberry Pi 4, 64-bit release | 333.07 → 95.74 | 302.44 → 71.93 | 303.41 → 73.76 |

On the 16-thread Ryzen 7 9800X3D, each native probe used one logical
CPU and cloned the preceding state outside the timer. Four warmups
preceded 40 measurements per event. The workstation was busy. Its
one-minute load average exceeded 30 at times and spot checks showed
zero idle CPU. All 40 release blasts fit the budget by thread CPU
time. By elapsed time the median was **18.00 ms** and 26 of 40
exceeded budget. The next two medians were 10.31 and 10.39 ms.
WebAssembly ran 30 pairs in alternating order after two warmups.

The Pi ran the two headless release probes at reduced scheduling
priority while Clock ran automatically. A two-second check before
the run showed 84% idle CPU across the four cores. The order was
original, optimized, optimized, original. Each batch ran two warmups
and 20 trials. Each trial copied the T64 state once and timed three
consecutive steps separately. Median elapsed times fell from 334.09,
303.18 and 304.04 ms to **95.95, 72.04 and 73.89 ms**. All 120
optimized steps exceeded budget. Temperature readings at the batch
boundaries ranged from 64 to 71 °C.

The costs later in the fall barely changed. In the desktop CI build,
first contact went from 9.67 to 9.24 ms, buckling from 9.46 to 9.61 ms
and frame failure from 3.96 to 4.14 ms.

## What stayed the same

The 27 earlier native examples and 11 scenario comparisons reproduced
their previous traces byte for byte. Six braking durations also gave
the same results. Across all nine escape presets, WebAssembly matched
the 5,400 native ticks except for tank position within 0.000004 m per
axis. A separate comparison of 305 pressure cases matched all 660,747
recorded wave samples and the resulting edits and kicks.

Both Pi builds conserved 21,635 cell equivalents through T600. The
cracks and release matched, as did the readings at seven checkpoints.
The slab came free at T67, hit at T348 and crushed the parked tank at
T392 with 100 armor left.

## Following the slab on the Pi

A separate release probe with source line information timed one whole
run. **426 of 600 ticks exceeded 16.67 ms** of thread CPU time. These
medians describe different ticks in a single run. They complement the
repeated trials above.

| Phase | Ticks | Median CPU | Within budget |
| --- | ---: | ---: | ---: |
| Before firing, after the first tick | 2–60 | 0.34 ms | 59 of 59 |
| Tipping toward the tank | 68–347 | 22.30 ms | 98 of 280 |
| First rigid hit through crush | 348–392 | 32.18 ms | 2 of 45 |
| After the tank is crushed | 393–600 | 57.74 ms | 10 of 208 |

The four slowest ticks were the four ground impacts. The second, T422,
took 182.94 ms and opened another 12 cells of road. In the same pass
the blast took 101.14 ms.

After timing, the probe separately sampled 36 repetitions of selected
ticks. At T65, 46% of 822 samples fell in the rock support code and
29% in the pulse code, counting inlined operations. At T67, 59% of
639 samples fell in the support code. In the desktop CI build the
factorization alone accounted for 28% of blast samples and 38% of
release samples. The desktop pressure wave took 35% of blast samples.

Once the rock is loose, collision detection is a better target.
Testing moving shapes for a collision during a step accounted for
119 of 262 samples at T365 and 123 of 473 at T470 on the Pi. The
next experiment should count which pairs trigger those tests as the
slab rolls over the tank and loose material. It should also sample a
ground impact directly. The sustained cost between impacts and the
four spikes may have different causes.
