# What one grain checks

At tick 470 in the [rolling debris experiment](orbital-debris.md),
one grain had to look past 39 round neighbors and five other shapes
to find the world boundary. Only six of those round neighbors had
solver contacts with the grain. The boundary itself had no contact
points with anything. Hundreds of grains were asking the same question.

Checking the boundary once per search cut graph visits by **89%**
across the parked replay. On the Pi 4 the simulation used **3.1% less
CPU time** over the ten seconds of play. The tank still fails under
the slab at tick 392.

## What can be shared

Continuous collision detection (CCD) looks for impacts along a
body's path. When a fast pair passes the thickness test, Rapier asks
how far apart the shapes were at their deepest recorded contact.
It walks a list of neighboring pairs until it finds the other
collider or runs out of neighbors. The graph can contain a pair
even when its shapes have no contact points. Rapier uses zero for
both a missing pair and a pair without points.

A polyline can surround the whole scene. Its bounding box overlaps
the grains even when they are far from its edges. At tick 470 the
736 distance requests from balls to polylines required 16,328 visits.
Starting those searches at the polyline would have taken 170,236.
Across all 600 ticks, picking the endpoint with fewer neighbors for
each CCD request would have saved just 20,590 of 5,337,926 visits,
even if counting neighbors were free.

The first polyline request takes the usual path. On a repeat, the
search checks the line's neighbors for any geometric contact point.
Even a speculative point with a small positive gap and no solver
contact ends the check and keeps the regular lookups. If every
manifold is empty, every distance query involving this line must
return zero. The search can reuse that answer while still testing
for future impacts.

Each first-impact search and each motion-clamping search checks at
most one line. Resweeps during clamping read the same immutable
contact graph. The answer expires at the end of the search and never
crosses a substep. There is no persistent cache or change to pair
order. The implementation lives in the vendored `ccd_solver.rs`.

## Counting the work

Separate observation builds traced both ends of every lookup. The
counts below include entries inspected by the shared checks. A visit
counts one entry read from a neighbor list. A pair can be visited
many times without generating a collision.

| Tick | Original visits | Direct visits left | Shared checks in entries | Total now |
| --- | ---: | ---: | ---: | ---: |
| 68 | 928 | 418 | 1,519 | 1,937 |
| 200 | 6,658 | 14 | 434 | 448 |
| 422 | 16,689 | 3,867 | 854 | 4,721 |
| 470 | 16,970 | 606 | 932 | 1,538 |
| 580 | 18,250 | 460 | 948 | 1,408 |
| All 600 ticks | 5,337,926 | 215,315 | 373,469 | 588,784 |

At tick 470 two scans of 466 entries answered 742 of 796 requests.
Across the replay the checks answered 240,079 of 253,949 requests.
Visits fell on 517 ticks, stayed level on 64 and rose on 19. At tick
68 the check answered just 42 of 74 requests. A long list and few
repeat requests can cost more than direct lookups. Other scenes
will have different tradeoffs.

## Time on the Pi 4

The headless release builds ran in original, updated, updated,
original order on a reserved Pi 4. Each run played the same 600
ticks at seed 7. For selected ticks the probe also restored the
preceding state, warmed up twice and measured ten repetitions.
The table gives medians of 20 repetitions per build. CCD times are
elapsed milliseconds. Whole steps use thread CPU milliseconds.
Copying state, drawing and the separate profiling runs are excluded.

| Tick | CCD before | CCD after | Whole step before | Whole step after |
| --- | ---: | ---: | ---: | ---: |
| 65 | 3.14 | 3.15 | 93.30 | 92.69 |
| 200 | 2.65 | 2.13 | 11.86 | 11.24 |
| 365 | 2.93 | 2.23 | 12.79 | 11.97 |
| 422 | 8.19 | 6.97 | 90.31 | 88.42 |
| 470 | 7.31 | 5.38 | 33.21 | 30.02 |
| 510 | 10.18 | 8.19 | 36.89 | 34.23 |
| 580 | 7.68 | 5.64 | 34.60 | 31.55 |

At tick 470 the first-impact search fell from 3.88 to 2.84 ms and
clamping from 3.41 to 2.46 ms. Ordinary detection took 7.66 ms
and solving took 5.88 ms after the change. These are independent
medians. Other stages also varied between runs.

The two continuous runs per build averaged 12.133 and 11.762 CPU
seconds respectively. Both original runs exceeded 16.67 ms elapsed
on 234 ticks. The updated runs did so on 234 and 229 ticks. Heavy
debris still exceeds the 60 Hz budget.

The workstation was busy throughout. At reduced priority the native
runs averaged 2.741 and 2.683 CPU seconds. Tick 580 rose from 6.92
to 7.21 ms there. The WebAssembly SIMD comparison at tick 470 took
8.20 and 8.00 CPU ms across 16 alternating pairs. Treat small timing
differences as observations from these runs.

## Checks on the physics

- The `ccd-diagnostics` regression in `world/tests/compound.rs`
  exercises an empty boundary, a speculative point, contact and a
  fast approach with one and four allowed CCD substeps.
- The trace retained 3,806,822 time-of-impact checks and 253,890
  sweeps. All 363,580 recorded solver points matched. The viewer
  places selectable grains at the last matching clamp. Ticks 425
  and 511 lack a clamp after the last contact update, so the viewer
  shows only totals and contacts there.
- Twelve native cases matched byte for byte across 64,260 rows and
  434,711 position and load samples from 367 impacts. The nine
  browser runs matched all 5,400 native ticks within 0.000004 m per
  tank position axis. The remaining recorded fields matched exactly.

A separate cost appeared when the narrow phase registered candidate
pairs. Its duplicate check read 5,499,834 entries over 164,417
requests. No duplicates occurred in this run. A useful next test is
whether searching from the shorter list saves time while preserving
the duplicate check and the order in which pairs enter the graph.
