# Rolling debris under the slab

In [Orbital Escape](orbital-escape.md), the parked tank is already
crushed by tick 392. At tick 470, 431 bodies are still active. Grains
roll under the slab and fall into two pockets in the road. The contact
graph holds 5,923 candidate pairs, 1,002 with solver contacts. Those
pairs give the solver 1,124 points to consider. A point can be present
before the surfaces press on each other.

The [previous experiment](orbital-pulse.md) shortened the four big
impacts. Between impacts the engine spends more time looking for
collisions than solving forces. **Remembering each pair with a bit**
cut the Pi 4's continuous collision checks at tick 470 from 9.50 to
7.21 ms. Over the full ten seconds of play the simulation used 5.3%
less CPU time.

## Why a pair can appear twice

Continuous collision detection (CCD) looks along the path each fast
body will travel. Two moving shapes can each find the other. Both
the first-impact search and the later motion-clamping search keep
track of the pairs they have seen. At tick 470 those two searches
visit 7,739 and 7,738 candidates, including self and reverse visits.
Filtering leaves 9,806 time-of-impact checks. Relative travel rules
out 9,010 of them. The remaining 796 require shape sweeps.

Each search previously inserted the sorted pair of collider arena
indices into a map. The local Rapier patch now assigns a bit to each
unordered pair of distinct slots below 1,024.
For slots `lo < hi`, row `hi` contains exactly `hi` bits and starts at
`hi * (hi - 1) / 2`. Slot `lo` selects the bit in that row.

The table grows as needed to at most 65,472 bytes. If either index
is higher, the original map handles that pair. Sparse worlds with few
sweeps and high indices can pay for clearing a mostly empty table.
The measurements below cover this debris scene only.

The collider set is immutable during each search. The table is local
to that search, so a later search sees every pair afresh even if a slot
has been reused. The first encounter still determines the order and
orientation passed to hooks and shape casts. Resweeps following a hit
use their existing logic. No new state enters a snapshot. See
`vendor/rapier2d/SPACEWARS_PATCH.md` for the scope of the patch.

## Finding collisions and solving them

These are median elapsed milliseconds from the Pi 4. Ordinary
detection includes the broad phase, narrow phase and final update
of the spatial index. Continuous checks include first-impact search
and motion clamping. The constraint solver applies forces. Each column
has its own median and other work also contributes to a simulation tick.

| Tick | Continuous checks | Ordinary detection | Constraint solver |
| --- | ---: | ---: | ---: |
| 200, falling | 3.51 → 2.74 | 2.66 → 2.68 | 2.27 → 2.26 |
| 365, buckling | 3.80 → 2.82 | 3.22 → 3.31 | 2.29 → 2.32 |
| 422, second strike | 9.90 → 8.21 | 8.62 → 8.63 | 4.51 → 4.56 |
| 470, rolling | 9.50 → 7.21 | 8.12 → 8.18 | 5.95 → 5.88 |
| 510, after the last strike | 12.62 → 10.04 | 8.73 → 8.85 | 6.39 → 6.30 |
| 580, settling | 10.13 → 7.50 | 8.74 → 8.90 | 6.16 → 6.18 |

At tick 470 the first-impact search fell from 4.97 to 3.76 ms and
motion clamping from 4.49 to 3.43 ms. Ordinary detection now costs
more than the continuous checks at this tick. Its narrow phase alone
costs 6.32 ms. At tick 510 the continuous checks still cost more.

## Whole simulation steps

The table gives median simulation thread CPU milliseconds. Each
device ran the original, new, new and original builds in that order.
Each run measured 600 consecutive ticks at seed 7, then restored
the state before each selected tick for two warmups and ten measured
steps. The medians combine 20 timed steps per build. Setup, copying,
drawing and separate profiling passes are outside the timer.

| Tick | Pi 4, 64-bit release | Workstation, CI profile |
| --- | ---: | ---: |
| 65, blast | 93.54 → 93.60 | 17.63 → 17.56 |
| 200 | 12.83 → 11.93 | 3.00 → 2.64 |
| 365 | 13.84 → 12.75 | 3.14 → 2.80 |
| 422 | 91.62 → 89.64 | 18.88 → 18.21 |
| 470 | 34.71 → 32.78 | 7.49 → 6.93 |
| 510 | 38.87 → 36.70 | 8.42 → 7.72 |
| 580 | 36.54 → 33.96 | 7.75 → 6.91 |

The original Pi runs took 13.25 and 12.87 CPU seconds. The new
runs took 12.37 and 12.36. The means were 13.06 and 12.36 seconds.
The elapsed cost exceeded 16.67 ms on 235 and 237 ticks before the
change and 234 ticks in both new runs. After the last strike, the
median CPU cost over ticks 496–600 was still 36.50 ms. The debris
does not yet fit a 60 Hz frame, even with rendering excluded.

The Pi had about 83% idle CPU in a two-second preflight sample.
Clock continued automatically alongside the reduced-priority probe.
Spot readings were 59.9–60 FPS and 65–72 °C. The [previous run](orbital-pulse.md)
had a different background game. Only compare builds within this set.
The workstation reported 0–0.06% idle CPU. Its full runs averaged
3.06 and 2.65 CPU seconds. Scheduling delays dominated elapsed time.
The two WebAssembly builds were essentially tied at tick 470, with
medians of 8.20 ms each in 16 alternating pairs on the workstation.

## What stayed the same

- The diagnostic regression in `world/tests/compound.rs` moves 171 rows
  of six balls together. The last row crosses slot 1,024. Each search
  visits both directions and admits each distinct pair once, across
  repeated steps. It runs in the physics diagnostics job with the
  `ccd-diagnostics` feature enabled.
- Across all 600 ticks the counts matched the [earlier CCD trace](orbital-contacts.md),
  including 3,806,822 time-of-impact checks and 253,890 shape sweeps.
  Both builds on both devices agreed on active and sleeping bodies,
  candidate pairs, contact pairs, contact points and CCD substeps.
- Twelve native scenarios matched the previous build byte for byte
  across 64,260 rows and 434,711 recorded position and load samples
  from 367 impacts. All 5,400 WebAssembly ticks matched the native
  readings within 0.000004 m per tank position axis. All other recorded
  fields matched exactly. The tank still fails with 100 armor left.
  The four ground impacts open 46 cells and the scene retains 21,635
  cell equivalents.

The offline replay marks the solver contacts from the last substep
of each tick. A separate capture reads them before the game removes
broken objects. It projects them in the planet frame at the start
of that substep, accounting for the planet's motion during the tick.
At tick 470 the difference averages 0.109 m. The frame itself shows
the result of the step. Fast pieces may have moved on. Arrows use
`body_contact_push`, which includes cached impulses on lasting
contacts. They illustrate direction and relative magnitude.

A useful next measurement is the cost of walking the existing contact
graph. Separate Pi samples caught `NarrowPhase::contact_pair` in 17
of 232 samples at tick 470 and 16 of 248 at tick 580. Count how many
entries each lookup visits and which shapes are responsible before
changing the graph.
