# What happens when the pillar breaks

In [Orbital Escape](orbital-escape.md), the parked tank fires once. The hill
cracks three times. A direct lookup in the support solver saves **11.7 ms**
across those three median steps on a Raspberry Pi 4. The first step alone
still needs about 91 ms of simulation thread time. At 60 Hz the budget
for an entire frame is 16.67 ms.

## The load moves after the shot

The shell cuts a notch under the cap. At tick 65 the solver checks 3,781
connections and opens a damaged vertical joint near the top of the
pillar. Gravity loads the remaining connections. At tick 66 a horizontal
joint fails on the left, then its neighbour fails at tick 67. No second
pressure wave is needed. The 474.5-tonne slab comes free in one piece.

The slab lands on the tank at tick 348 and crushes it at 392 with 100
armor left. The next two blows reach the road at ticks 406 and 422,
opening 15 and 12 cells. The following two blows hit the **stump** at
436 and 495, opening 11 and 8 cells. The contact height rises from
about 34.25 m on the road to 39.75 m and 39.25 m on the stump.
The final blow breaks nine connections inside the slab without splitting
it into separate bodies.

## Where the time goes

The [collision sweep measurements](orbital-sweeps.md) left most of the
blast unaccounted for. The support calculation runs after the terrain
commit. Timing just the release inside that commit misses half the blast
and nearly all the terrain work on the next two steps.

These are median elapsed milliseconds on the Pi with the direct lookup.
Two instrumented passes each used two warmups and eight measurements
per event, copying the state before each step outside the timer. The
columns are disjoint. Each has its own median, so row sums can differ
slightly from the measured total.

| Tick | Hill support | Ground pulse | Slab pulse | Other terrain commit | Rest of step | Total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 65 | 45.50 | 30.40 | — | 6.30 | 8.14 | 90.52 |
| 66 | 43.09 | — | — | 0.36 | 18.79 | 62.43 |
| 67 | 53.29 | — | — | 0.42 | 13.59 | 67.13 |
| 406 | 0.20 | 23.10 | 31.45 | 8.44 | 18.04 | 81.23 |
| 422 | 0.22 | 22.19 | 31.39 | 8.56 | 24.08 | 86.34 |
| 436 | 0.23 | 15.06 | 31.53 | 10.09 | 29.70 | 86.98 |
| 495 | 0.18 | 15.52 | 31.24 | 9.57 | 28.64 | 85.88 |

With `ccd-diagnostics`, wrap the whole siege step in
`step_diagnostics::measure`. Subtract `release.pressure` and
`slab.propagate` from `terrain.commit` to get the other commit work.
Subtract the commit and `hill.support` from elapsed time to get the
rest of the step. The timing of `release.publish` can include calls
from both paths. It is already counted. The timers stay out of regular
builds.

## Changing the support lookup

The [skyline factor](orbital-fracture-cost.md) keeps only the part of
each matrix row from its first neighbour through its diagonal. During
back substitution, a column crosses many such rows. The old code built
a slice for each candidate row and counted back from its end. The new
code counts back directly from the stored diagonal index. An index at
or before the preceding diagonal falls outside this row. Every row has
at least one block, so counting back by the row difference is safe.
The arithmetic and the order of subtraction stay the same.

Saving products in a temporary buffer made an isolated test slower.
The direct lookup needs no buffer. On the blast tick, the median time
to build the gravity load and solve for motion went from 14.08 to
10.47 ms. Factoring the matrix still took 29.60 ms. The paired
instrumented passes ran original, direct, direct, original.

A separate comparison used 64-bit release builds without the extra
timers. Both used the parked tank and seed 7. Each build ran four
batches of 12 trials per tick after two warmups per batch, with the
second group of four batches reversing the order of the first. Each
step started from its own saved state.

| Event | Original CPU | Direct CPU | Original elapsed | Direct elapsed |
| --- | ---: | ---: | ---: | ---: |
| Blast, 65 | 94.32 ms | 90.77 ms | 94.77 ms | 91.67 ms |
| Second crack, 66 | 65.93 ms | 62.05 ms | 66.09 ms | 62.41 ms |
| Release, 67 | 70.45 ms | 66.22 ms | 70.62 ms | 66.77 ms |

Every direct batch had a lower median CPU time than every original
batch at the same tick. The sum of the three medians fell from 230.70
to 219.04 ms, a 5.1% reduction. All 144 direct measurements exceeded
the frame budget. The headless probes ran at reduced priority alongside
automatic Clock play. No probe timed rendering. The workstation had
effectively no idle CPU, so it supplied correctness checks only.

## Checks and limits

The release traces matched for all eight Pi batches, including the
three crack locations, energies and failure prices. All four longer
passes conserved 21,635 cell equivalents through tick 600. On the
workstation 2,328 solves with varying row lengths matched bit for bit.
Twelve native replay sets reproduced 64,260 rows and all 434,711 load
samples across 367 impacts. The browser matched the nine native driving
choices over 5,400 ticks within 0.000004 m per axis for tank position.
The other recorded fields matched exactly.

The direct build took 10.95 and 10.96 seconds elapsed for the two
600-tick passes. The lookup only affects supported rock. Most of the
difference between full passes arose elsewhere, so the three-step result
does not establish a whole-game speedup.

Across either direct pass, ground and slab pulses together accounted for
about 0.23 seconds. Depositing and settling loose material took about
1.00 second. After the crush, even excluding the four new impacts,
191 or 192 of the 204 remaining ticks exceeded budget. The next useful
terrain measurement is to separate `loose::commit_deposits` from
`fracture::settle` and count how many grains and dust packets actually
settle on those ticks.

## Follow-up: three bit-exact Pi 4 optimization passes

Three subsequent passes merged on `main` (`#1112` integrated via `#1117`,
`#1121`, and `#1125`) cut the 600-tick parked Orbital Escape run on
`sw-picade-2` to less than half its direct-lookup time while preserving
bit-exact simulation output:

- **Pass 1 (`#1112`, `#1117`):** optimized Rapier narrow-phase, CCD, and
  solver hot paths, tightened fracture waves and loose-material settling,
  and added bounded 2-thread burst parallelism (`SPACEWARS_PARALLEL_WORKERS=2`,
  zero helper wakeups during quiet ticks).
- **Pass 2 (`#1121`):** added parallel dense/sparse fracture kernels,
  narrow-phase contact caching, and terrain commit fast paths.
- **Pass 3 (`#1125`):** cached inline ball radii on `Collider`, indexed
  active narrow-phase edges, inlined `EventSortKey` fields, vectorized 2D
  tangent/velocity solver updates, deduplicated `PairBits` lookups in the
  broad phase, and tightened fracture wave, pulse emission, and nested
  dissection work.

Each pass was verified on `sw-picade-2` with paired A/B/B/A 64-bit headless
release runs (seed 7, parked tank, 600 ticks) and 10-repetition paired
medians for the three opening break ticks (no rendering included):

| Stage (2 threads unless noted) | 600-tick total | Mean tick | Heavy rubble (T450–600) | Ticks > 16.67 ms | Blast T65 / T66 / T67 median |
| --- | ---: | ---: | ---: | ---: | --- |
| Direct lookup (`3009a8ee`, 1T) | 10.96 s | 18.26 ms | — | — | 91.67 / 62.41 / 66.77 ms |
| After Pass 1 (`d66a2c79`) | 6.14 s | 10.22 ms | 18.32 ms | 99.5 | — |
| After Pass 2 (`27a26831`) | 5.33 s | 8.87 ms | 16.31 ms | 61.5 | 43.00 / 20.80 / 26.20 ms |
| After Pass 3 (`ee2c380d`, 2T) | 5.04 s | 8.39 ms | 15.64 ms | 56.0 | 42.92 / 18.81 / 24.25 ms |
| After Pass 3 (`ee2c380d`, 1T) | 5.52 s | 9.20 ms | 17.31 ms | 77.5 | — |

The Pass 3 table rows come from `pass3-final-abba.log` (recorded on the
pre-guard Pass 3 commit `4d813fbd`, with `27a26831` in the same A/B/B/A
series); Pass 1 comes from `pass2-final-abba.log`. Quiet ticks (T1–64)
kept zero helper wakeups (`pass3-abba.log`). Every ARM64 run produced the
same end record (21,635 cells conserved, three cracks at T65–67, 474.5 t
release at T67, tank strike at T348, crush at T392 with 100 armor, 4
landings opening 46 cells with 0 stale), and x86_64 `--escape` traces
matched `main-d66a2c79-escape.log` byte for byte in both 1-thread and
2-thread runs.

Remaining over-budget ticks are concentrated in the opening blast and the
four major slab impacts (35–43 ms), where further bit-exact micro-tuning
faces diminishing returns; cutting those spikes under 16.67 ms would need
a non-bit-exact or cross-tick scheduling change, and interactive Pi 4
headroom now depends on measuring rendering alongside simulation.
