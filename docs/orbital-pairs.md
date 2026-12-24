# Two grains, 206 checks

In the parked [Orbital Escape replay](orbital-lookup.md), two grains
under the slab enter the contact graph 206 times. Their surfaces stay
at least 22 cm apart in all 697 detection passes that include both
grains. The solver never reports a contact between them.

The graph tracks pairs that **might** touch. Rapier finds them by
looking for overlapping rectangles in its spatial index. The rectangles
can extend well past the edges of moving objects. Here are three
successive readings for those two grains. Their rectangles overlap on
the horizontal axis throughout.

| Tick | Gap between surfaces | Vertical extents of the stored boxes | Pair in the graph |
| --- | ---: | --- | --- |
| 470 | 0.2286 m | Overlap by 13.4 cm | Yes |
| 471 | 0.2285 m | Separated by 2.6 cm | No |
| 472 | 0.2284 m | Overlap by 13.4 cm | Yes |

The second ground impact offers another example. Two grains enter
the graph once at tick 422 and have a solver contact on the final
pass of 172 ticks. A solver contact can precede a push. The viewer
shows the final pass for each tick and counts registrations across
all passes.

## What changes when a pair comes back

There were 164,417 requests to add a contact pair in 600 ticks at
seed 7. Of these, 149,926 involved colliders that had already been
paired and then separated in the graph. Collider generations distinguish
a new piece of debris from a previous occupant of its slot. No request
in this replay duplicated a pair still in the graph. Duplicate reports
are legal and can arise when two colliders switch from sensors to
solid objects together.

The original check follows links through the first collider's list
of neighbors, looking for the other collider. I measured two alternatives.

- **Shorter list.** Count neighbors as edges enter and leave the graph.
  Look for a duplicate from the endpoint with fewer neighbors. Keep
  insertion order and orientation unchanged. The counts help most when
  one object has many more neighbors than the other.
- **Pair table.** Use one bit per unordered pair of distinct collider
  slots below 1,024. A clear bit proves the pair is new. On a set bit
  or an out-of-range slot, use the original duplicate check. The graph
  still owns the contact data and determines the order of every pair.

The local branch keeps the table. Its implementation is shared with
[the CCD searches](orbital-debris.md). Each continuous collision
search starts with an empty table of its own. The registration table
lasts as long as the contact graph. Removing an edge clears its bit.
Removing a collider clears all its incident bits before the slot can
be reused. Changing a graph node's index leaves collider slots intact.

The table grew to 16,352 bytes of bits here. Its limit is 65,472 bytes.
A sparse world can pay for empty rows. A world clone copies the table.
A snapshot omits it. The first registration after a restore rebuilds
it from the remaining edges.

## Registration time on a Pi 4

| Method | Neighbor entries read by the duplicate check | Registration time over 600 ticks |
| --- | ---: | ---: |
| Original list | 5,499,834 | 367.0 ms |
| Shorter list | 3,839,137 | 346.7 ms |
| Pair table | 0 | 199.6 ms |

All 164,417 bit checks found a clear bit. All pairs fit in the table.
The counts cover only the duplicate search. The times cover the full
`register_pairs` call, including additions and removals. The table
reduced that time by **45.6%**. Each total is the mean of two runs.

| Tick | Original list | Shorter list | Pair table |
| --- | ---: | ---: | ---: |
| 65 | 0.449 ms | 0.199 ms | 0.126 ms |
| 200 | 0.361 ms | 0.389 ms | 0.240 ms |
| 365 | 0.507 ms | 0.534 ms | 0.353 ms |
| 422 | 2.664 ms | 1.826 ms | 1.059 ms |
| 470 | 1.390 ms | 1.550 ms | 0.958 ms |
| 510 | 1.500 ms | 1.676 ms | 1.098 ms |
| 580 | 1.600 ms | 1.801 ms | 0.994 ms |

The Pi ran headless release builds at reduced priority alongside
automatic Clock play. For these measurements, separate builds moved
Rapier's narrow-phase timer around registration alone. The order was
table, original, shorter list, then the reverse. The selected ticks
show median elapsed times from 20 repeats per build. Each run restored
the preceding state, warmed up twice and measured ten steps. Copies,
setup, drawing, tracing and CPU sampling were outside the timers.

## The whole simulation

With the normal timers the Pi ran original, shorter list, table, then
the reverse. Over ten seconds of game time, average simulation thread
CPU time was 11.962 s, 11.852 s and 11.861 s respectively. The table's
**0.84%** reduction is smaller than the variation between the original
runs, 11.668 s and 12.256 s. In the ordinary narrow phase, elapsed
time fell from 2.454 s to 2.320 s with the table.

The median whole step at tick 470 rose from 31.28 to 31.86 CPU ms.
The original runs exceeded 16.67 ms elapsed on 230 and 233 ticks.
The table runs did so on 228 and 237 ticks. Heavy debris still exceeds
the 60 Hz budget. The cabinet reported 60 FPS at the checks around the
normal runs. One reading between the two shorter-list runs with the
isolated timer was 54 FPS. The next check and the final check read 60.
There were no kiosk restarts.

The workstation had no idle CPU at preflight. The reduced-priority
CI builds averaged 2.621 and 2.544 CPU seconds in original, table,
table, original order. In 16 alternating WebAssembly SIMD pairs, tick
470 took 8.63 and 8.35 CPU ms. These are observations on a busy host.

## Checks and next measurement

- Independent traces agreed on additions, removals, ball poses, the
  ordered contact graph and its active contact flags in all 762 passes.
  All 363,580 recorded solver points matched. The tank was still crushed
  at tick 392 with its armor intact.
- Twelve native cases matched byte for byte across 64,260 rows, 367
  impacts and 434,711 samples of positions and signed loads. All 5,400
  browser ticks matched within 0.000004 m per tank position axis. All
  other recorded fields matched exactly.
- The regressions in `world/tests/contact_pairs.rs` cover repeated
  reports across the table limit, cloning, restoring, sensor transfers,
  separation and slot reuse.

Only 959 of the 123,841 registrations between balls had overlapping
boxes when recomputed from the current collider state at detection.
The stored tree boxes overlapped for every one. Next, trace when those
boxes grow and which movement each expansion protects. A smaller box
can miss a future impact. The same contacts, sweeps and fracture
results remain the checks for any change.
