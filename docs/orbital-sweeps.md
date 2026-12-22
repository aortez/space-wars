# Why the second sweep matters

At tick 411 in the parked [Orbital Escape replay](orbital-boxes.md),
two grains under the slab each have a radius of 6.25 cm. The first
collision search estimates at most 3.94 cm of relative travel. After
the solver applies forces, the second search estimates 12.80 cm.
That clears their 12.50 cm threshold by just 3 mm. The full shape test
finds an impact 2.37 ms into the substep. Rapier limits the motion
of both grains.

A bigger estimate can also give a miss. These examples use the final
physics substep of each tick. All three pairs have the same threshold.

| Tick | Travel bound in first search | Travel bound after solving | Second search |
| --- | ---: | ---: | --- |
| 406 | 0.07 cm | 26.01 cm | Full test found no impact |
| 411 | 3.94 cm | 12.80 cm | Impact at 2.37 ms |
| 439 | 8.27 cm | 12.60 cm | Impact at 7.19 ms |

## What actually repeats

Continuous collision detection (CCD) looks along a body's path for
impacts between ordinary collision updates. The first search can
shorten a substep to account for an early impact. The solver applies
forces and resolves contacts. The clamping search then checks how far
bodies can travel with their updated velocities. An impact can prompt
another search with one body held at its impact pose.

The cheap rejection test uses the length of the difference in linear
velocities plus an allowance for each body's rotation. Rapier multiplies
that speed bound by the current search interval. A bound below the
combined shape thickness rules out a full test. Otherwise Rapier also
checks the recorded contact distance before testing the shapes. The
time limit can change even inside one search as earlier hits turn up.

The 600 ticks at seed 7 included 762 physics substeps. They produced
1,922,662 first-search checks, 1,881,743 clamp checks and 2,417
follow-up checks. Matching unordered collider pairs by slot and
generation **within each substep** gave 1,868,763 pairs common to
the two main searches.

- Only two matches had identical linear velocities, spin and maximum
  radii for both bodies. Neither had the same time limit. The combined
  speed bound matched bit for bit just 19 times.
- Of 181,070 colliders queried in both searches, counted once per
  substep, only 2,971 had identical swept query boxes.
- Both searches rejected 1,736,254 pairs on thickness alone. The first
  search rejected another 4,666 on thickness that the second search
  reconsidered. Contact distance ruled out nine of those, leaving
  **4,657 full shape tests**.

Those tests predicted 41 impacts. After accounting for earlier hits,
36 of the predictions put at least one body into the set whose motion
Rapier limits. They accounted for 63 individual body limits across
substeps, including repeat appearances by the same body. Of those 36
pairs, 28 were two balls. The recorded time is the predicted impact
time. Rapier also enforces a minimum amount of motion when integrating
the final pose.

This rules out blindly reusing the first rejection. It does not imply
that all 4,657 tests are necessary under every possible algorithm.

## Reuse the part that stays fixed

Local shape geometry stays fixed throughout a physics step. The
[earlier thickness cache](picade-late-match-physics.md#whole-step-thickness-cache--october-11)
already shares compound measurements across substeps. The experiment
uses a table indexed by collider slot for the first 1,024 slots,
allocated on demand. Higher slots retain direct queries for ordinary
shapes and a map for compounds. All entries expire when the physics
step finishes, before shape edits or handle reuse.

The table cut ordinary shape measurements from 6,924,615 to 144,093.
Compound measurements stayed at 3,830. Every pair still gets the same
relative motion calculation. The cache saves no state in snapshots.

## Timing on a Pi 4

The Pi ran 64-bit headless release builds at reduced priority alongside
automatic Clock play. The first series ran original, cached, cached,
original. The second reversed that order. The table gives means per
600-tick replay over four runs of each build. CCD time is elapsed time
inside the physics step. It is already included in total elapsed time.

| Measurement | Original | Cached |
| --- | ---: | ---: |
| First search | 1.229 s | 1.175 s |
| Clamp search | 1.085 s | 1.026 s |
| All CCD work | 2.339 s | 2.226 s |
| Simulation thread CPU | 11.070 s | 11.081 s |
| Simulation elapsed | 11.152 s | 11.187 s |

All four cached runs spent less time in CCD than any original run.
The mean reduction was 4.8%. Whole-replay CPU times overlapped,
ranging from 10.83 to 11.27 s originally and 10.86 to 11.55 s with
the cache. Every run had at least 222 steps over 16.67 ms elapsed,
even before drawing. Clock remained active and its sampled frame
rate varied from 49 to 60 fps during the first series.

The workstation had 0.03% idle CPU before measurement. The CI build
used 4.1% less thread CPU time and 25.6% more elapsed time there.
These runs give no reliable estimate of interactive performance.
Keep the change experimental pending a clear whole-game benefit.

## Checks

Separate observation builds recorded both searches and their decisions.
The two motion traces were byte-identical across 4,546,672 records.
The ordered contact graph, contact flags, sampled points and push
vectors also matched. An additional run logged the predicted impacts
and the bodies chosen for clamping. Removing those events reproduced
the same motion trace. No follow-up search returned an indistinguishable
hit for a pair credited with a clamp.

Twelve native scenarios matched the previous 64,260 output rows, 367
impacts, 8,808 impact frames and 434,711 position and load samples.
Nine browser replays matched across 5,400 ticks within 0.000004 m per
tank position axis. The other recorded fields matched exactly.
Tests cover a radius change on the same handle, repeated searches,
disabled CCD and a row of balls straddling the table limit.

The next measurement worth separating is the cost of releasing terrain.
On the Pi the pillar breaks at tick 65 in about 93 ms, of which CCD
uses about 3 ms. The terrain trace on the workstation puts most of
that tick's terrain work in releases. Measure the release stages on
the Pi before choosing another optimization.
