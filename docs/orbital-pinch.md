# Orbital Pinch

Try **One tonne of rock** in **orbital-pinch.html**. Leave the gun
at 8.33° and play **Cascade**, then **Pinch**. Press **M** after
each run to see tick 144. On the first run the four-cell strip takes
one hit. Three cells crack and all four stay together. On the second
run another block catches the far end. Three cells come loose and
the last one cracks.

This local Terrain Lab experiment builds on
[Orbital Cascade](orbital-cascade.md). It keeps the six-wave budget
and lets two impacts act on one block in the same physics step.
Ordinary matches keep their existing rules.

## Watching the fall

**orbital-pinch.mp4** shows three comparisons in one minute.
The left and right views run the simulation separately with the same
tank controls. During the close-up the rocks hold their pre-cut poses.
The outlined cells belong to the middle block. Both panels trace the
same cells. Orange shows compression and blue shows tension. The
graph counts cells freed by collisions between moving blocks.

In the offline player, **Run demo** or **F** repeats the shot.
**P** pauses. Drag **View tick** to review the fall. **Latest**
returns to the live state. **G** switches cameras.

- **Blocks** or **M** opens the featured tick. Choose another tick in
  the list to review the last 48 ticks with collisions. Press
  **.** or drag the slider to inspect 24 samples over 8.49 ms.
  Each label gives the work available to that pair. On a pinch,
  **Outer** counts cells opened on the outside block. **Middle**
  counts the shared block once. The counts cover the whole pulse.
- **B** shows the last shell pulse into the planet. **N** shows the
  strongest landing. Press the same replay key again to return.
- In **One tonne of rock**, move the aim slider and choose **Try it**.
  The angle carries over when switching rules. At 7.67° the block
  is squeezed without breaking. At 16.33° the floor gives way.
- **R** resets for manual play. Drive with **A/D**, release to brake,
  pan with **←/→**, set power with **↑/↓** and fire with **Space**.
  **J** changes weapons, **E** switches the route brake and **Tab**
  changes seats. **2P** uses the
  [shared keyboard controls](orbital-fracture.md#offline-controls).

## Three shots

Seed 7, 90 settling ticks, one 48 m/s shot on tick 61. The 17° shot
hits on tick 66. Both 8.33° shots hit on tick 65. All three free
28.5 tonnes of rock. Each row below gives values at tick 360.

| Floor and elevation | Rule | Pairs | Pinches | Opened | Fines |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 m, 17° | Cascade | 22 | 0 | 42 | 288 |
| 1 m, 17° | Pinch | 13 | 1 | 44 | 208 |
| 1 m, 8.33° | Cascade | 19 | 0 | 28 | 288 |
| 1 m, 8.33° | Pinch | 20 | 2 | 44 | 352 |
| 2 m layered, 8.33° | Cascade | 17 | 0 | 27 | 336 |
| 2 m layered, 8.33° | Pinch | 18 | 1 | 44 | 304 |

A pinch counts as two pairs. **Opened** counts cells converted to
clods or fines by block impacts. Each half-metre cell weighs 0.25 t.
**Fines** counts individual grains left in the world from all sources.
Pulverizing one cell produces 16 grains. A block splitting into two
solid pieces does not add either piece to the opened count.

**Corner to corner, tick 151.** A 2.25-tonne block gets hit near
opposite corners. The two contacts have 57.53 and 38.46 kJ available.
Seven of the nine cells in the middle block come loose, along with
three on one outer block and two on the other. The single hit in
Cascade frees four middle cells and four outer cells. The pinch
produces more full-size clods. By six seconds there are 80 fewer
fine grains.

**Three heavy blocks, tick 139.** All three weigh three tonnes.
Adding the two independent estimates gives 75.08 kJ but the three
blocks together lose only 31.90 kJ of relative motion. The new rule
reduces both shares to fit. Four cells open compared with six in
Cascade. The pieces then collide differently. A second squeeze on
tick 154 frees nine cells and splits a quarter-tonne piece off the
middle block.

**One tonne of rock, tick 144.** The first hit keeps its 39.76 kJ
in both runs. The opposing hit contributes 25.33 kJ. The four-cell
strip takes half of each. The two outer blocks shed five cells
between them. With the three cells from the strip, the running count
jumps from 12 to 20. The floor stays up in both runs.

## How two impacts share one field

1. Keep Cascade's ground reservation and its strongest independent
   pairs. Each pair costs two wave slots. If two slots remain,
   find the strongest eligible contact with exactly one selected
   body and a third unused block. All three must be dynamic terrain.
   A second manifold between the same bodies cannot qualify.
2. Work in the shared block's local frame. The two outward normals
   must be at least 120° apart. The line from each contact to the
   other must point into both faces. The entry cells can be up to
   ten columns and ten rows apart so that the 61-cell window centred
   between them has at least 25 cells on each side of both entries.
3. Each pair starts with [its own work estimate](orbital-collision.md#paying-for-both-cuts).
   Measure the total kinetic energy of the three bodies before and
   after the rigid solve. For each unique pair, multiply squared
   relative velocity by the product of their masses divided by twice
   the total mass. Sum those terms and add each body's spin energy
   once. Common orbital translation cancels out. If the two work
   estimates together exceed the measured loss, reduce both by the
   same factor. A nonpositive group loss leaves the original pair
   alone.
4. Each contact sends half its work into the outer block and half
   into the shared block. Superpose both expansions on the latter
   before moving any springs. If the two sources reinforce each
   other, scale their initial kinetic energy down to the budget when
   needed. If they cancel, the lower energy limits the cut. Integrate
   the field once. Each cell has one strain history and can be
   released only once.
5. Check the three field revisions and reserve room for all the
   disconnected solids, clods and fines before applying any edits.
   A stale field or shortage cancels that whole group. Other
   independent groups can still commit. Every queued contact expires
   at this material update.

There is room for at most one pinch per tick. It uses four wave
slots even though it solves three fields. A landing can use one slot.
Independent contacts take priority, so a full batch leaves no room
for a pinch. This experiment treats the two blows as simultaneous
within the 1/60 s step. Slow, sustained loading and a block pressed
against the planet are outside this rule.

## Checks

On a slab one metre wide and 1.5 m tall, a 4 kJ blow to either side
caused no damage alone. Together they removed the middle row and
separated the other rows into two rigid pieces. Reversing the
source order gave the same result. A separate test drove three
blocks together with and without a common drift. With only two
wave slots free, the same contact produced an ordinary pair.

Across 88 native shots on four floors, 17 shots produced 20 pinches.
Thirteen pinches freed cells in the middle block. One freed cells
only on an outside block, three only cracked cells and three left
all three blocks intact. Of the 79 cells released during pinches,
39 came from the shared block. The sweep had no stale or refused
groups. Separate tests invalidated the last field or left too few
debris slots. Neither case changed any of the three fields at commit.

The six runs agreed between native and WebAssembly builds at 270
checkpoints. All 22 aim settings on the layered floor matched at
the measured endpoints. Fourteen earlier examples reproduced their
saved output byte for byte.

All six demonstrations and the longer mixed-control checks retained
19,271 cell equivalents. Longer sequences diverged between targets.
At tick 1,794 of the native layered run, one release needed 303 clod
slots with 267 available and stayed in place. A separate native
stress run on the thin floor held nine more releases. None was a
paired cut.

## Cost on the workstation

For each featured tick, start from a clone just before the material
update. Alternate the two rules, discard four warmups per rule, then
measure forty steps per rule. Cloning and rendering are excluded.
These times include the full physics step and the consequences of
different cuts, so they do not isolate the cost of the two sources.

| Tick | Cascade median | Pinch median | Pinch 95th percentile | Pinch median thread CPU |
| ---: | ---: | ---: | ---: | ---: |
| 151 | 6.96 ms | 6.75 ms | 7.96 ms | 6.73 ms |
| 139 | 7.44 ms | 6.50 ms | 8.50 ms | 6.42 ms |
| 144 | 11.48 ms | 10.26 ms | 12.33 ms | 10.25 ms |

All 240 timed native steps fit in 16.67 ms. After a warmup, the
browser simulation in Node took 8.75 ms at the median and 15.17 ms
at the 95th percentile. On the busy workstation 55 of 2,160 steps
exceeded 16.67 ms elapsed, including 17 of the 1,080 Pinch steps.
The slowest step took 45.61 ms. Using calling-thread CPU time, 28
steps exceeded 16.67 ms. These tests omit drawing and history
recording. Pi timing remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_pinch
cargo test --locked --profile ci -p scenario-spacewars --lib -- terrain::fracture::tests::pinch
cargo test --locked --profile ci -p engine-rapier --lib -- terrain::loose::impact::tests terrain::pulse::wave::tests
SPACEWARS_ORBITAL_SIEGE=pinch cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The native client starts on the one-metre floor. The other options
are `pinch-solid`, `pinch-layered` and `pinch-thick`. Use **Num 4/6**
to drive. Hold **PageDown** with **4/6** to pan or **8/5** to change
power. **Home** fires, **T** changes weapons and **R** resets.
The offline player adds the timed comparisons and pulse inspection.
