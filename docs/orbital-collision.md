# Orbital Collision

Watch the thin piece sliding down the left wall in **Midair break**.
A three-tonne block catches it about five metres above the floor.
Six of the seven cells in that thin piece break away. The remaining
quarter-tonne piece hits the floor nine ticks later.

This local Terrain Lab experiment adds collisions between moving
terrain blocks to [Orbital Breakthrough](orbital-breakthrough.md).
A single contact can now send a [stress wave](orbital-shock.md)
into each rock. The feature runs only in the new collision shafts.
Ordinary matches keep their existing rules.

## Try it

Open **orbital-collision.html** offline or watch the three comparisons
side by side in **orbital-collision.mp4**. The film runs two instances
of the game. The player lets you take either seat.

- Select **Midair break** and **Run demo**. Compare **Both faces**
  with **Chips only**. In both versions the gun breaks rock, falling
  blocks can damage the planet and ledges can give way.
- Choose **Blocks** or press **M**. The strongest recorded pair opens
  first. Use the list to jump to **T130** or **T152**. In **Two
  broken faces**, try **T155**. The list holds up to 48 contacts.
- The rings mark the entry cells. Each label gives the mass of that
  rock before the cut and the result of the pulse. Orange shows
  compression and blue shows tension. Drag the slider or press **.**
  to step through 24 samples spanning 8.49 ms. Each grid rotates
  with its block. The preview holds the shapes still during the wave.
- **B** shows the latest shell pulse into the planet. **N** shows the
  strongest landing pulse. **P** pauses. Use **View tick** to review
  the demo and **Latest** to return. **F** repeats the shot. **G**
  cycles through the fall, whole shaft and floor cameras.
- In **One tick of aim**, choose an angle and **Try it**. Both
  versions use the new collision rules. Each extra tick pans the
  gun by two thirds of a degree.
- **R** resets for manual control. Drive with **A/D**, release to
  brake, pan with **←/→**, set power with **↑/↓** and fire with
  **Space**. **J** switches weapons, **E** toggles the route brake
  and **Tab** changes seats. **2P** uses the
  [shared keyboard controls](orbital-fracture.md#offline-controls).

**Pairs** counts contacts selected for two waves, including those
that leave both pieces intact. **Peak** gives the largest shared
budget in kJ. **Opened** counts cells converted into clods or fines
by these waves. The older chipping rule and the ground have separate
counters. **Below** weighs block cells and full-size clods currently
under the dashed line within the shaft width. Each cell is half a
metre across and weighs 0.25 tonnes. The reading excludes fines and
the planet field. The film graphs it over time and marks the first
joint release in red.

## Six shots

Each run starts with seed 7 and 90 settling ticks on the rotating
planet. At 60 Hz the tank fires once at 48 m/s on tick 61. The
shell strikes on tick 66. The shaft is nine metres wide. The table
gives the state at tick 360, six seconds into the run.

| Floor | Aim | Moving blocks | Pairs | Peak kJ | Opened | Below |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| 2 m solid | 16.33° | Chips only | — | — | — | 0 t |
| 2 m solid | 16.33° | Both faces | 19 | 145.2 | 49 | 47.75 t |
| 1 m solid | 17.67° | Chips only | — | — | — | 43.50 t |
| 1 m solid | 17.67° | Both faces | 19 | 82.6 | 40 | 43.50 t |
| 2.5 m layered | 17.00° | Both faces | 11 | 41.8 | 18 | 0 t |
| 2.5 m layered | 17.67° | Both faces | 27 | 138.3 | 46 | 45.25 t |

**Midair break.** Each shot frees 29.25 tonnes of blocks. At tick
130 the two pieces meet at 8.02 m/s along the
contact normal. The shared budget is 10.69 kJ. The large piece
survives intact. The thin piece sheds six clods. At tick 139 the
landing pulse comes from a 0.25-tonne remnant and delivers 20.18 kJ.
With chips alone a 1.75-tonne piece delivers 76.21 kJ. The weaker
landing is the one followed by a collapse. The contacts and load
have moved. At tick 143 the supports release 16.25 tonnes. A later
145.24 kJ collision at tick 152 pulverizes five cells and frees
three more as clods. Falling rock can take parts of the floor and
walls with it, so more can end up below than the shot first released.

**Two broken faces.** Both floors lose their ledges at ticks 142
and 143. On tick 155 two three-tonne pieces close at 10.27 m/s
and separate at 1.02 m/s. They share 79.94 kJ. Both shed four
clods. In the end the two runs have the same mass below the line.
The chip control leaves 24.00 tonnes in free blocks and 86 loose
clods across the world. The paired response leaves 19.50 tonnes
in free blocks and 101 loose clods.

**One tick of aim.** At 17° a thin piece breaks high in the shaft
at tick 85. The floor holds the pile for six seconds. At 17.67°
the floor releases 16.50 tonnes at tick 142. Twelve ticks later
a pair hits at 15.84 m/s and opens another nine cells.

## Paying for both cuts

1. Capture each eligible fragment's motion, centre of mass, mass
   and terrain revision before the rigid body solve. Inspect the
   first 512 contact events. Give the existing landing calculation
   first choice and exclude its source from block pairs this tick.
2. Use a single contact's two local points and normal. Include spin
   when measuring the closing and rebound speeds. Require more
   than 2 m/s closing speed and a positive normal impulse. Estimate
   the available work as half the normal impulse times the difference
   between closing and rebound speeds.
3. Cap that estimate by the drop in the pair's kinetic energy over
   the solve. Use the reduced mass times half the squared relative
   velocity, plus the two rotational energies. A shared drift
   contributes no work. Keep the strongest positive result. Suppress
   the ordinary chip request for each selected body this tick.
4. At the next material update process shots and landings first.
   Recheck both bodies, revisions and entry cells. If either side
   has changed, discard the pair. Each contact gets one attempt.
5. Assume equal impedance and give half the work to each field.
   Each wave sees its own intact shape, weak seams and exposed faces.
   Unused energy stays unspent. Split available fine capacity evenly.
   Check the combined demand for pieces, clods and physics IDs before
   editing either rock. If it fits, apply both plans. Debris inherits
   the parent motion and gets its local launch velocity. The rigid
   body solver has already applied the collision impulse.

## Limits and checks

This is a bounded estimate. Other simultaneous contacts can affect
the measured energy loss. Only one moving pair can launch waves per
tick. Other fragments retain the ordinary chipping rule. Loose clods
and fine grains can collide but cannot start these waves. The pair
can produce new fines. It does not lift resting grains off its faces.

In 88 native runs covering 22 angles on four floors, 1,000 selected
pairs opened 1,699 cells. In 243 contacts both blocks shed cells.
No pair went stale or ran out of room. All six demonstrations kept
19,271 cell equivalents. Native and browser measurements agreed at
216 checkpoints and at the endpoints of all 22 thick-floor shots.
Twelve earlier examples reproduced their recorded output byte for byte.

Three longer runs per target mixed the ship and tank controls for
1,800 ticks each. Both versions conserved material. The hit counts
diverged. Nine releases in the native thin-floor run needed more
clod slots than were free. Those releases stayed in place. None of
the six long runs refused a paired cut. Tests also change one source
before commit and leave only enough IDs for one side to confirm that
neither field receives a partial cut.

On a busy workstation the first warmed Node run took 10.55 ms at
the median and 28.42 ms at the 95th percentile. In 519 of 2,160
ticks the elapsed time exceeded the 16.67 ms budget for 60 Hz.
A repeat measured 13.04 ms and 44.36 ms respectively, with 880
ticks over budget. On that repeat the simulation thread itself
used 8.18 ms at the median and 16.48 ms at the 95th percentile.
Even counting only that thread, 102 ticks went over budget.
These figures cover all six shots, including both controls. They
exclude startup, history, diagnostics and drawing. The workstation
load makes this a poor estimate of the incremental cost of paired
collisions. Pi timing remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_collision
cargo test --locked --profile ci -p scenario-spacewars --lib -- terrain::fracture::tests::collision
cargo test --locked --profile ci -p engine-rapier --lib -- terrain::loose::impact::tests
SPACEWARS_ORBITAL_SIEGE=collision cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The native client opens on the solid two-metre floor. Also try
`collision-thin`, `collision-layered` or `collision-thick`. Drive
with **Num 4/6**. Hold **PageDown** with **4/6** to aim or **8/5**
to set power. **Home** fires, **T** switches weapons and **R**
resets. The timed shots and replay controls are in the browser player.

[Orbital Cascade](orbital-cascade.md) lets several independent pairs
break on the same tick and measures the cost of those extra waves.
