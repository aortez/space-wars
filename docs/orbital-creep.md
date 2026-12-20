# Orbital Creep

Fire at **5°** and watch the foot of the stack. The column stops
on a tilted piece of stone that weighs just 1.5 tonnes. About a
second later the tip turns to dust and the column falls again.
There is only one shot.

This is an opt-in experiment in the local Terrain Lab. It adds slow
crushing to [Orbital Pinch](orbital-pinch.md). Pinch still handles
the initial collisions in both versions. Ordinary matches keep their
existing rules.

## Watch and play

**orbital-creep.mp4** puts the same controls through two independent
simulations. The dashed square on the left marks the position being
studied on the right. The right panel follows one cell at a time.
The crack and strength bar show its durability. The graph counts
individual fine grains. Vertical marks line up the breaks in both
views. Camera movement, annotations and playback speed belong to
the recorder.

Open **orbital-creep.html** offline. Choose **Creep** for sustained
crushing or **Pinch** for the comparison. **F** or **Run demo** starts
the shot again. In **Right to left**, move the aim slider and choose
**Try it**. Switch rules to repeat that elevation.

- After the run, press **L** or choose **Break** to see the tick
  before a crushed cell gives way. Press **.** to step through the
  break. Press **L** again to visit the next one. **View tick**
  scrubs through recorded poses. **Latest** returns to the live game.
- **Load** is the supported force on the marked cell. **Cell** shows
  the remaining durability. Orange marks an overload, green marks a
  lighter load and white marks failure. A mark may move when another
  cell takes the weight. A thin outline shows other overloaded cells.
  **Crushed** counts cells turned into fines by sustained loading.
- **P** pauses. **G** changes the camera. **B**, **N** and **M**
  inspect the last shell pulse, strongest landing and recorded
  block impacts when available. Use the same key to return.
- **R** resets for manual play. Drive with **A/D**, release to brake,
  pan with **←/→**, set power with **↑/↓** and fire with **Space**.
  **J** changes weapons, **E** switches the route brake and **Tab**
  changes seats. **2P** uses the
  [shared keyboard controls](orbital-fracture.md#offline-controls).

## Three ways to lose a support

Seed 7, 90 settling ticks, one shot on tick 61 at 48 m/s. Each run
lasts six seconds at 60 ticks per second. Fines include all sources.
Each cell weighs 0.25 t and yields 16 physical grains when crushed.

| Floor and angle | Break ticks with Creep | Fines with Pinch | Fines with Creep |
| --- | --- | ---: | ---: |
| 2 m layered, 5° | 320 | 144 | 160 |
| 1 m, 7° | 201, 300, 303 | 224 | 272 |
| 2 m layered, 9.67° | 260, 331, 336 | 208 | 256 |

**The last foothold.** A 30.75-tonne shelf lets go on tick 76.
The detached column tips into the shaft. There are no fracture
waves between moving blocks in either run. On the right the same
contact cell stays loaded from tick 263 through 320. The tip still
has 100 points on tick 268. It has two on tick 319. On the next
tick, 290 kN of supported load finishes it. The comparison cell
keeps all 100 points. From tick 319 through 360, the centre of
the same 4.25-tonne block at the top drops 0.44 m with Creep and
0.14 m with Pinch. Both centres start at the same height, 31.91 m
in the planet frame.

**A head start.** Both runs have 31 block impacts that free 25 cells.
One corner of a half-tonne block is already down to two points when
it takes the weight on tick 191. The corner crumbles ten ticks later.
A cell on a 1.25-tonne block holds for 2.12 seconds before breaking.
A third cell fails 50 ms later.

**Right to left.** This shot frees 28.5 tonnes directly. A full-strength
cell in a 0.75-tonne block begins to wear on tick 205. By tick 260
it is gone. Cells on a 1.75-tonne and a 2.25-tonne block follow.
Change the elevation to **13°** for a pile that carries a light load
without any crushing. At **17°** the floor opens and a support fails
in the lower chamber on tick 307.

## How weight damages rock

1. After each physics step, inspect slow contacts on detached blocks.
   Skip rocks still held by shelf joints. The vertical axis runs from
   the planet centre through each block's centre of mass. Subtract the
   planet's motion at that position. The block centre and contact point
   must each move at most 0.5 m/s relative to the planet. Relative speed
   across the contact has the same limit.
2. A downward force must act above the centre, an upward force below.
   Each normal must be within 60° of vertical. Project the positive
   normal impulse from the final solve onto this axis, excluding the
   warm start. Divide by the full step in seconds to obtain kN.
   This can undercount a step split by continuous collision detection.
3. Group top contacts by the cell they touch. If the support underneath
   is smaller than the total downward force, scale all top loads down
   in proportion. Follow the most heavily loaded cell on each block.
   The block's own weight alone cannot wear it. An unloaded face,
   change of cell or outside edit resets contact time and fractional
   wear. Whole points already lost stay lost.
4. Give a new contact 0.1 s to settle. A 0.5 m cell presents 0.2 m²
   in the terrain solver's 0.4 m rock slice. The trial bearing strength
   starts at 100 kPa, or 20 kN on this face. Each point of durability
   lost lowers the threshold by 0.5 kPa. Each kPa over the limit costs
   0.6 points per second, capped at 120 points per second. These are
   experimental rates. A sharp spike cannot spend a full cell's worth
   of strength in one step.
5. Commit whole points through the same material edit used by the
   cutter and treads. Shell, landing and block impacts go first.
   Discard stale readings. When a cell reaches zero, check room for
   all new solids and all 16 grains before changing the field. The
   grains inherit rigid motion with zero added launch speed. They can
   settle and pack through the existing dust system.

The rule follows one top cell per detached block, up to 64 blocks.
The contact traversal shares a budget of 4,096 pairs, manifolds and
solver contacts. An incomplete block is skipped. It does not consume
any of Pinch's six wave slots. This model approximates surface wear.
It does not yet trace the load through interior cells, shear a bridge
sideways or erode the planet itself.

## Checks and limits

Across 88 shots on four floors, 44 runs crushed at least one cell.
Another 25 scored the surface without breaking through. In the other
19 runs there was no wear. The 59 failures occurred in groups of one
to three per run. The first failure came as early as tick 201 and
as late as tick 358. All runs balanced their material. No run
exhausted the traversal budget. Two stale samples were discarded.

The existing pool holds 384 fine grains. On the thick floor, the
16.33° and 17.67° shots filled it. A total of 40 attempts to finish
a cell were held back in those two runs. These count individual
attempts, including fresh loads on the same remaining point of rock.
A denied attempt spends no durability. A new contact can try again
after a fresh settling interval. Increasing capacity or letting
crushed rock fall as larger clods would change this result.

The native and browser builds agreed on every recorded tick in the
six comparisons, including load and cell strength. The 22 end states
on the adjustable floor matched on the measured values. The fifteen
earlier demonstrations reproduced their prior records byte for byte.
The three 30-second mixed weapon runs on each platform maintained
the material count. The longer fights can develop differently on
native and WebAssembly. Check their balances independently.

## Workstation timing

The native test alternated the two rules and timed the first break
tick of each comparison. It cloned the state before timing, discarded
four warmups per rule and kept 40 steps per rule. The CPU column
measures the calling thread. The first two time columns include
scheduling delays.

| Tick | Pinch median | Creep median | Pinch / Creep median CPU |
| ---: | ---: | ---: | ---: |
| 320 | 3.73 ms | 4.08 ms | 3.72 / 4.08 ms |
| 201 | 9.95 ms | 10.58 ms | 9.90 / 10.53 ms |
| 260 | 11.61 ms | 13.11 ms | 9.63 / 10.21 ms |

Nine of 240 native steps exceeded 16.67 ms elapsed, four of them
under Creep. All 240 were under that budget in calling-thread CPU
time. These figures include the different consequences of each
break. They do not isolate contact sampling.

On the busy workstation the browser simulation in Node took 8.44 ms
at the median and 41.49 ms at the 95th percentile over 2,160 steps.
476 exceeded 16.67 ms elapsed. Four exceeded that threshold in
calling-thread CPU time. Both tests exclude drawing and history
recording. Pi timing remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_creep
cargo test --locked --profile ci -p scenario-spacewars --lib -- terrain::fracture::tests::crushing
SPACEWARS_ORBITAL_SIEGE=creep cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The native client starts on the layered floor. Other options are
`creep-thin`, `creep-solid` and `creep-thick`. Use **Num 4/6** to
drive. Hold **PageDown** with **4/6** to pan or **8/5** to change
power. **Home** fires, **T** changes weapons and **R** resets.
The native readout follows the strongest current load. The offline
player also shows individual failures and the comparison replays.
