# Orbital Cascade

Open **orbital-cascade.html**, choose **Two at once** and run the
demo. At tick 152 four blocks break in one sixtieth of a second.
The first collision frees seven cells. A quieter hit just to its
right frees four more. Switch to **One pair** and repeat the same
shot to see what happens when only the stronger contact sends waves.

This local Terrain Lab experiment extends
[Orbital Collision](orbital-collision.md). Each impact still has
to pay for damage with motion lost in that collision. Several
independent pairs can now break in one tick. Ordinary matches keep
their existing rules.

## Watch the fall

The one-minute **orbital-cascade.mp4** runs the same three shots
side by side. In the offline player, choose **One pair** or
**Cascade** to start a run. **F** repeats it.

- **Blocks** or **M** opens the featured tick. Choose another tick
  in the list to see all its impacts together. The player keeps up to
  48 ticks with block impacts. In manual play it opens the busiest
  recorded tick first.
- A, B and C mark separate contacts, ranked by available work.
  Each label shows that pair's budget in kJ and the result across
  both faces. Orange shows compression and blue shows tension.
  The rock shapes stay still while the waves play across them.
  Drag the slider or press **.** to inspect 24 samples over 8.49 ms.
- **B** shows the last shell pulse into the planet and **N** shows
  the strongest landing pulse. Press the same key to leave a replay.
  **P** pauses. Use **View tick** and **.** to review the fall.
  **Latest** returns to the current tick. **G** changes the camera.
- In **A chain reaction**, move the aim slider and choose **Try it**.
  Switching between the rules keeps that angle. Each step gives
  the barrel one more tick to pan, or two thirds of a degree.
- **R** resets for manual control. Drive with **A/D**, release to
  brake, pan with **←/→**, set power with **↑/↓** and fire with
  **Space**. **J** changes weapons, **E** switches the route brake
  and **Tab** changes seats. **2P** uses the
  [shared keyboard controls](orbital-fracture.md#offline-controls).

**Pairs** counts block collisions selected for waves. **Max/tick**
is the most pairs resolved in one step. **Opened** counts cells
turned into clods or fines by these collisions. The film graphs
that count and marks the featured tick. Ordinary chips, shells and
ground damage have separate counters. **Fines** counts individual
fine grains still in the world, from all sources. A pulverized cell
yields 16 grains. Each half-metre cell weighs a quarter tonne.

## Three comparisons

Every run uses seed 7 and the same 90 settling ticks. The tank brakes,
pans up from 5° and fires once at 48 m/s on tick 61. The shell hits
on tick 66. The figures below are readings at tick 360, six seconds
after the start. A simultaneous tick has at least two selected pairs.

| Floor and aim | Rule | Pairs | Simultaneous ticks | Max/tick | Opened | Fines |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1 m, 15.67° | One pair | 20 | 0 | 1 | 24 | 208 |
| 1 m, 15.67° | Cascade | 24 | 1 | 2 | 27 | 208 |
| 1 m, 7.00° | One pair | 26 | 0 | 1 | 25 | 224 |
| 1 m, 7.00° | Cascade | 31 | 4 | 3 | 25 | 224 |
| 2 m layered, 16.33° | One pair | 25 | 0 | 1 | 58 | 256 |
| 2 m layered, 16.33° | Cascade | 32 | 2 | 2 | 72 | 336 |

**Two at once, tick 152.** Pair A closes at 16.75 m/s. Its
123.34 kJ budget opens seven cells, including two that pulverize.
Pair B consists of two one-tonne pieces meeting at 6.31 m/s.
Their 19.49 kJ opens two cells on each face. At tick 151 both runs
show ten opened cells. One tick later the counts are 17 and 21.
Later contacts narrow that difference to three. Both floors hold.

**Six waves, tick 170.** Three pairs use all six waves. The first
pair has 51.22 kJ and sheds five cells. The other two have 4.05 and
1.13 kJ. Their waves travel through the blocks without opening cells.
Both runs finish with 82 loose clods and 15.75 tonnes in free blocks.

**A chain reaction, tick 157.** The weak bottom layer has already
given way. Pair A sheds seven cells in each run. In the cascade,
pair B also frees one cell and cracks two. This changes how the
next pieces meet. Five more cells open on the very next tick in
the cascade. By tick 166 the counts are 48 and 61. At six seconds
there are 14 more opened cells and 80 more fine grains in the
cascade. The amount of rock below the dashed line stays close,
44.25 tonnes in the control and 43.75 in the cascade.

## Shared processing budget

One game tick has room for six impact waves in the new shafts.
A landing takes one slot when present. Each block pair needs two,
so a tick can admit three pairs or one landing and two pairs.
Gunfire has its own path. The limit is deterministic and independent
of the frame rate.

1. Examine the first 512 contacts. Reserve the body delivering
   the strongest eligible ground impact. Rank eligible block
   contacts by the [estimated work](orbital-collision.md#paying-for-both-cuts).
   Equal values keep the old preference for the later event.
2. Take the strongest remaining contact whose two bodies are still
   free. Repeat until there are fewer than two slots left. This
   greedy rule favours the strongest individual hits. A block
   cannot spend the same loss twice. Unselected bodies retain their
   ordinary chip checks. No excess contact waits for a later tick.
3. At the next material update, process the selected pairs in order.
   Both waves in a pair use the two pre-cut fields and each receives
   half the available work. Debris slots are shared. Each pair
   checks both revisions and the combined release capacity before
   changing either field. If one pair is stale or cannot fit,
   the other independent pairs still get their turn.
4. Keep all the latest pairs and their waves together for replay.
   Clip each wave's scan to its own field bounds while preserving the
   original cell order and grid indices. A tiny block can skip most
   of the empty space in the 61-by-61 window.

A third block pressing on an already selected body still participates
in the rigid body solve. Its contact with that body cannot start
another wave this tick. Loose clods and fine grains cannot initiate
waves. [Orbital Pinch](orbital-pinch.md) lets two opposing impacts
act on one block and caps their work at the combined loss of the
three bodies.

## Checks and cost

Across 88 native shots on four floors, 38 shots had simultaneous
impacts. The solver selected 1,093 pairs, including 74 ticks with
multiple pairs. Three ticks used three pairs. The waves opened
1,728 cells. No selected pair went stale or ran out of space. In a
separate four-pair test the strongest three received waves and the
remaining pair kept its chip checks. A second test changed one
field before commit. The other pair still freed its four cells once.

Native and browser runs agreed at 216 checkpoints and on the
measured endpoints for all 22 aim settings on the layered floor.
Thirteen previous examples reproduced their saved output byte for
byte. The six demonstrations and longer mixed-control runs kept
all 19,271 cell equivalents. The longer runs diverged across targets.
An additional native thin-floor run reached the clod limit and
held nine releases. None was a paired cut.

For each featured tick the workstation repeated the native step
40 times per rule after four warmups. Each run started from a clone
of the state just before that tick. The two rules alternated order.
The measurement excludes cloning and drawing.

| Tick | One pair, median | Cascade, median | Cascade, 95th percentile |
| ---: | ---: | ---: | ---: |
| 152 | 6.43 ms | 6.54 ms | 6.96 ms |
| 170 | 7.75 ms | 7.69 ms | 8.64 ms |
| 157 | 8.35 ms | 8.49 ms | 11.54 ms |

All 240 timed native steps fit within 16.67 ms. Across the six full
runs in Node, the warmed browser simulation took 6.16 ms at the
median and 11.58 ms at the 95th percentile. Eleven of 2,160 steps
exceeded 16.67 ms. The slowest took 28.08 ms. These timings exclude
rendering and the replay history. Workstation load varies. Pi timing
remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_cascade
cargo test --locked --profile ci -p scenario-spacewars --lib -- terrain::fracture::tests::cascade
cargo test --locked --profile ci -p engine-rapier --lib -- terrain::loose::impact::tests
SPACEWARS_ORBITAL_SIEGE=cascade cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The native client starts on the solid two-metre floor. Other options
are `cascade-thin`, `cascade-layered` and `cascade-thick`. Drive with
**Num 4/6**. Hold **PageDown** with **4/6** to aim or **8/5** to
change power. **Home** fires, **T** changes weapons and **R** resets.
The browser player adds timed shots and wave inspection.
