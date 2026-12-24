# When two grains need a contact record

In the parked [Orbital Escape replay](orbital-pairs.md), two grains
are 26 cm apart at tick 377. By tick 384 they overlap by 1.3 cm. The
collision tree put them on the list early enough to catch the impact.
The engine can wait those seven ticks to allocate storage for a contact.

The local change does that for **all pairs of balls** in the shared
physics world. The tree, collision order, continuous sweeps, solver
settings and prediction distance stay the same.

## What the tree remembers

The collision tree keeps a rectangle for each collider. A request to
store a new one can come from the current pose, the initial sweep for
the first impact, the later sweep to limit motion, or the final update
after a step. Each sweep includes predicted motion.

A new leaf starts at the requested size. When a request extends beyond
the existing rectangle, Rapier replaces it and adds padding on all four
sides. While requests still fit, Parry keeps the old rectangle. The
padding here is 10 cm per side. Rapier multiplies its change detection
factor of 0.01 by the scenario's tolerance setting of 10. Distances
in the world are still in metres.

The pair that enters the graph 206 times illustrates what happens on a
moving planet. Both grains have a radius of 6.25 cm. They travel about
10 cm each tick in world coordinates while their relative positions
barely change. Their rectangles get replaced at different times.

| Tick | Gold grain's last replacement | Blue grain's last replacement | Stored boxes, vertical axis | Surface gap |
| --- | --- | --- | --- | ---: |
| 470 | First sweep at 469 | First sweep at 468 | 13.4 cm overlap | 22.86 cm |
| 471 | First sweep at 469 | First sweep at 470 | 2.6 cm gap | 22.85 cm |
| 472 | First sweep at 471 | First sweep at 470 | 13.4 cm overlap | 22.84 cm |

The original sweep requests at tick 470 leave a vertical gap of 6.6 cm.
Adding the two margins accounts for the full 13.4 cm overlap.
Across all 600 ticks at seed 7, the stored rectangles overlapped in
123,841 ball pair registrations. The original requests that gave rise
to those rectangles overlapped in 1,569. Recomputing ordinary bounds
at the time of detection gave 959 overlaps. These last two measurements
answer different questions. Neither predicts all later contacts.

## A smaller margin changed the fight

A separate build capped the padding on each side at a tenth of the
shorter side of the requested box, up to the usual 10 cm. Across the
fight the number of ball pairs examined fell from 1,357,905 to 693,493,
counting every pass. The fights diverged early, so the totals include
different motion and a different number of passes.

- At tick 66, the second pass had the same 255 active pairs in a
  different order. The set of active pairs first differed on the
  third pass of tick 68.
- At tick 69, the first difference in the tank's reported vertical
  position was about 0.061 mm.
- The tank was crushed at tick 355 with the smaller margin. At that
  instant the original tank still had full frame strength. Its frame
  failed at tick 392, about 0.62 seconds later.

The smaller margin remains outside the game. The comparison establishes
an outcome change. It does not isolate which difference caused the
earlier collapse.

## Allocate at the first point

Parry normally stores a contact manifold for a new pair of balls even
when it has no points. The engine dispatcher now asks Parry's own
ball contact routine to fill a temporary manifold first. A point
within the prediction distance counts even before the surfaces touch.
Once there is a point the engine keeps the manifold and uses normal
dispatch for every subsequent update, including separation and
recontact. Existing workspaces and other shapes also follow the usual
path. The pair stays in the graph throughout its normal lifetime.

| Across 762 collision passes | Original | Deferred storage |
| --- | ---: | ---: |
| Checks between balls | 1,357,905 | 1,357,905 |
| Checks returning a point | 254,218 | 254,218 |
| First allocations of contact storage | 123,841 | 1,683 |

The last row counts a vector growing from zero capacity. It measures
allocation events in the contact path, excluding the graph itself and
the rest of the heap. Of the 1,683 first points, 683 arrived on the
registration pass and 1,000 later. Of those later contacts, 776 started
with disjoint unpadded requests and 900 with disjoint ordinary bounds.
These groups overlap. A test that dropped a pair permanently after an
initial miss would lose contacts.

Saving the world before a first point can now serialize a pair with
zero manifolds instead of one empty manifold. The bytes can differ.
Code that enumerates raw manifolds or expects callbacks for empty ones
can observe the change. No empty ball queries had contact modification
enabled in this replay. The dispatcher tests cover the prediction
boundary, continued contact with saved data, separation and recontact.
The world test restores an empty pair and drives the fast ball across
the other in one step with one and four continuous collision substeps.

## Pi 4 measurements

The Pi ran the 64-bit headless release probe at reduced priority
alongside automatic Clock play. The run order was original, deferred,
deferred, original. The totals cover 600 simulation steps without
rendering, setup, copies or tracing. Independent sampling repeats were
outside those timings.

| Whole replay | Original | Deferred storage |
| --- | ---: | ---: |
| Thread CPU seconds | 11.477, 11.512 | 10.838, 10.936 |
| Elapsed seconds | 11.512, 11.569 | 10.926, 10.952 |
| Ticks over 16.67 ms elapsed | 228, 231 | 217, 221 |

Mean CPU time fell 5.3% in this scene. Both new runs still exceed
the ten seconds of game time. The blast alone takes about 93 ms.
The workstation had 0.06% idle CPU before its comparison. There the
CI build used 1.8% less thread CPU time and 4.0% more elapsed time.
Scheduling makes that a weak estimate of interactive performance.

Each selected step below ran ten times per build in each half of
the comparison after two warmups. Values are medians in milliseconds.
The narrow phase includes more than the ball queries. Its elapsed
time and whole-step CPU time are separate measurements.

| Tick | Event | Narrow phase elapsed, before → after | Whole step CPU, before → after |
| --- | --- | ---: | ---: |
| 65 | Pillar breaks | 0.94 → 0.90 | 92.46 → 92.66 |
| 365 | Buckling | 2.31 → 2.14 | 11.91 → 11.48 |
| 422 | Second road impact | 5.69 → 5.19 | 86.59 → 86.07 |
| 470 | Rubble | 6.02 → 5.38 | 30.29 → 29.11 |
| 510 | Settling | 6.38 → 5.80 | 34.10 → 32.61 |
| 580 | Runout | 6.22 → 5.67 | 31.55 → 30.45 |

## Checks on the retained change

- The ordered contact graph and active flags matched the previous
  build on all 762 passes. The continuous collision counters matched
  on all 600 ticks with timing fields removed.
- The same 474.5 tonne slab came free at tick 67 and struck the tank
  at 348. The tank failed at 392. Four road impacts opened 46 cells
  and the simulation accounted for all 21,635 cell equivalents.
- Twelve native cases matched across 64,260 output rows, 367 impacts,
  8,808 impact frames and 434,711 position and signed load samples.
  Across nine browser replays the largest tank position difference
  from native was under 0.000004 m per axis. The other recorded
  fields matched across all 5,400 ticks.

The ordinary collision pass still tests the geometry of each pair.
In the separate continuous collision path, about 3.55 million of
3.81 million time-of-impact candidates fail the relative motion
test. A useful next measurement is how often the two sweeps in a step
read the same motion and bounds, and which inputs change during the
solve.
