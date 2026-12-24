# When the slab lands

In [Orbital Escape](orbital-escape.md), the 474.5-tonne slab starts
to fall on tick 67. It hits the parked tank on tick 348 and crushes
the frame on tick 392 with 100 armor left. Four blows open 46 cells
in the road. Ten seconds of this simulation now cost **13.49 seconds
of CPU time on a Pi 4**, down from 20.57. That still exceeds the budget
for 60 Hz, even before drawing.

## Why a distant wall mattered

[Timing the pillar break](orbital-fracture-cost.md) showed expensive
collision checks long after the blast. The culprit was the outer edge
of the world. Its 192 segments form a ring. The box around that ring
overlaps every grain inside it. At tick 365, just eight queries against
that edge visited 1,516 parts of compound bodies.

The [compound collision check](compound-ccd-pruning.md) already
bounds the region each part can sweep through in one time interval.
The dispatcher now applies those bounds to the tree of segment boxes
and to the other shape. Both can move. The boxes include a margin for
rotation between endpoints, even around an offset pivot, plus room
for rounding. If no segment can touch the other shape, the query ends
there. A possible hit or uncertain bound keeps the original collision
test, including its ordering of equally early hits.

Over 600 ticks, the filter ruled out all 241,351 queries against the
ring. They involved 238,575 balls, 2,654 compound bodies and 122 convex
polygons, counting repeats. The compound queries alone had visited
490,560 parts. Counts for the other pairs stayed the same at every tick.
These counts come from a separate run with diagnostics enabled.

## What happens inside the rock

Skipping unreachable walls brought the Pi's second ground impact from
183.02 to 163.24 ms in the first comparison. Of 1,291 samples taken
during that optimized impact, 828 were in the code that propagates
loads through the slab.

Each joint joins a cell to its right or upper neighbor in the rock's
own coordinate system. Even as the rock turns, the joint can read
normal and tangential velocity directly from those two axes. The
solver now uses that fact to calculate both velocity and force. It
selects the larger absolute load before storing each peak, retaining
the first signed value on a tie. The 384 integration steps, 24 sample
frames, damping, fracture costs and energy limits are unchanged.

The second ground impact opens two joints in the slab, at 3.04 and
3.95 ms into the tick. A quarter-tonne chip breaks free. The pulse
keeps spreading. Only 17 cells register in the first sample, compared
with 1,153 in the last. The fourth impact opens nine more joints, yet
the remaining slab stays in one piece. Each sample shows the largest
load by magnitude over 16 steps and hides values at or below 0.0001 kJ.
A blank cell can still transmit a small force.

## Measuring both changes together

These are median milliseconds of simulation thread CPU time in a
fresh comparison against the original build. The parked tank uses
seed 7. Compare within each column.

| Event | Pi 4, 64-bit release | Workstation, CI profile |
| --- | ---: | ---: |
| Blast, T65 | 94.45 → 94.70 | 18.41 → 18.12 |
| Tipping, T200 | 16.16 → 13.10 | 3.99 → 2.93 |
| Buckling, T365 | 32.61 → 14.06 | 9.69 → 3.04 |
| First ground impact, T406 | 158.55 → 141.69 | 34.33 → 29.05 |
| Second ground impact, T422 | 182.93 → 149.04 | 41.87 → 30.45 |
| Rolling debris, T470 | 56.66 → 35.96 | 15.17 → 7.70 |
| Fourth ground impact, T495 | 181.91 → 149.09 | 40.45 → 30.57 |

Both machines ran the original, optimized, optimized and original
builds in that order. Each batch timed a complete 600-tick run. At
each event it also copied the preceding state outside the timer,
warmed up twice and measured ten separate steps. The table combines
20 repetitions per build. Full-run totals exclude those repetitions,
profiling, drawing and setup.

The Pi ran the headless probes at reduced priority alongside Clock.
A preflight sample showed about 83% idle CPU across four cores.
Temperature readings ranged from 66 to 73 °C. The two original runs
used 20.54 and 20.59 CPU seconds. The optimized runs used 13.22 and
13.76. By elapsed time, **236 and 249 of 600 ticks** still exceeded
16.67 ms, down from 442 and 444. The median tick from first contact
through the crush took 13.53 ms of CPU time. After the crush the
median was 37.52 ms.

The 16-thread Ryzen 7 9800X3D workstation was busy. Its one-minute
load average reached 43 and a spot check found zero idle CPU. The
probe ran at reduced priority on one logical CPU. CPU totals fell
from 5.73 and 5.64 seconds to 2.97 and 3.00. The optimized runs took
5.82 and 8.13 seconds by elapsed time. Scheduling delays make these
poor estimates of frame pacing on an idle machine.

## Checking the outcome

- 4,096 comparisons with Parry's default dispatcher matched hit times,
  normals and contact points in both argument orders. Separate tests
  cover a gap in a wall, an exact touch and a rotating segment that
  hits between disjoint endpoint positions.
- The 27 native examples and 11 variants matched the previous traces
  byte for byte after the collision change. Rechecking the 12 runs
  that exercise the fault example after the force change also matched.
  Across 367 impact events, the two versions agreed on all 434,711
  recorded sample positions and signed loads, bit for bit.
- All nine WebAssembly presets matched the 5,400 native ticks to
  within 0.000004 m per tank position axis. The other recorded fields
  matched exactly. Both Pi builds conserved all 21,635 cell equivalents
  and opened the same 46 cells in four impacts.

## Where the remaining time goes

In a separate sampling pass over 32 repetitions per selected event,
705 of 1,167 samples at T422 still fell in the slab's internal force
calculation. At T470, 179 of 261 fell in Rapier. The next experiment
should measure how much of the rock is still moving as a rigid body
at each step. Any way to skip work there needs to preserve small
loads below the display threshold and reproduce the same signed peaks,
cracks and pieces. The sustained cost of moving debris needs its own
measurement.
