# Orbital Fault

A tank cuts four cells from the underside of a bluff. One more
laser pulse leaves the hole the same size and brings down 50.5 tonnes
of rock. The last six breaks happen after the tank stops firing.

[Orbital Cleave](orbital-cleave.md) gave the rock four places to
split. Here the map supplies the outline of the hill. Every shared
face above the road can break, including the connections to the
foundation. Both untouched hills stand for the full eight-second
test. The shorter one has 703 initial connections, the taller 788.

## Try the last pulse

In the offline player, select **One pulse** and **86 pulses**.
When **Spreads** appears, click it to rewind to tick 145. Choose
**Drive from T145**. The game pauses with one crack in the cliff.
Press **Fire ×1** once, then step with **.** six times. Press **P**
to let the block fall. Try stopping at 85 pulses instead.

| Tank pulses | Cells cut | Broken faces | First block released | Road cells dislodged by landing |
| ---: | ---: | ---: | ---: | ---: |
| 78 | 3 | 0 | None | 0 |
| 85 | 4 | 1 | None | 0 |
| 86 | 4 | 8 | 50.50 t at tick 152 | 15 at tick 194 |

The tank raises the barrel for 33 ticks and starts firing at tick 61.
The first break occurs at 139. At 145 the most heavily loaded face
has 1.108 kJ of elastic energy available to open it. Its remaining
fracture cost is 1.125 kJ. The final 0.125 kJ pulse weakens the rock.
The face now needs 1.050 kJ and has 1.105 kJ. It opens.

At tick 147 the next break starts over two metres away, near the
surface. The path turns through both horizontal and vertical faces.
The last link gives way at 152. A single block of 202 cells moves
independently. Its impact sends a second pressure wave through the
road. The laser still shows four cuts.

### Wait four seconds

Run **85 pulses**. Drag **View tick** to 385, choose **Drive from
T385**, click **Fire ×1** and resume with **P**. The first crack
survived four seconds of waiting. The next seven faces break in
exactly the same order as before. The same mass comes loose six
ticks after the shot.

The two blocks move differently. Fifteen seconds after the last
pulse, the first block's reference point has dropped 2.56 m in
planet coordinates. The delayed block has dropped 8.4 cm and has
sent no pressure wave into the road. A third run, firing at tick
466, hits the road and opens 15 cells again. This is sensitive to
the precise state at release. The experiment does not establish
what holds the second block up. Measuring the contacts at the
jagged edge would help distinguish a jam from a numerical effect.

## Shells and driving

**Cannon** adds a half-metre layer to the bluff. The tank fires a
single 48 m/s shell at tick 61. Change how long the turret pans.
Use **Shell** to inspect the initial pulse and **Landing** to see
the strongest later pulse. Both have a slider for the wave.

| Ticks raising the barrel | First break | First block released | Road response |
| ---: | ---: | ---: | --- |
| 32 | 63 | 49.25 t at 69 | Two cells opened at 157 |
| 33 | None | None | None |
| 35 | 62 | 47.00 t at 68 | Two cells opened at 158 |

Each recorded landing also isolates a 0.25 t chip. The chip has
lost its path to the foundation and becomes a separate body. The
release total includes the chip. The loose mass display measures
what is detached at the current tick.

In **Get clear**, a fixed laser fires at 80° from tick 90 through
167. The first crack opens at 128. A 48.5 t block comes loose at
165. Each driver applies power for 195 ticks. The green line marks
the original lip at x = 6.25 m in planet coordinates.

- Starting at tick 6 gets the tank centre across at 163, two ticks
  before the release. The landing opens 19 road cells.
- Starting at 105 gets across at 265. Two impacts open nine cells.
- Starting at 205 leaves the tank 1.59 m short at the end of eight
  seconds. The landing opens 14 cells. All three tanks survive.

**Take wheel** pauses before firing or driving. Hold **A/D** to
drive. Release to brake. **Left/Right** pan the barrel, **Up/Down**
set power, **J** switches weapons and **Space** fires. **Z** runs
the fixed laser. **Tab** changes seats. **L** cycles events, **H**
toggles the load display, **G** changes view and **F** replays.

## What breaks a face

The lab builds a grid of half-metre rock cells above the road,
with the surviving row underneath acting as a fixed foundation.
Each cell can translate in two directions and rotate. The existing
beam model supplies axial, shear and bending stiffness. The load
comes from each cell's weight under local planetary gravity and
spin. The weaker neighbour's remaining durability scales both
stiffness and the cost of opening a face. An intact face costs
1.5 kJ. Compression alone cannot open it.

For every connected face the solver compares the elastic energy
in opening, slip and bending against that cost. The display shows
up to 32 loaded faces, with warmer colours closer to failure.
Red traces the breaks. At most one overloaded face breaks per
tick, starting with the highest energy to cost ratio. Both cells
keep their mass. The solver redistributes the load on the next
tick and skips unchanged, stable terrain.

A connectivity check starts at the foundation. A group that
cannot be reached through intact faces enters the existing
terrain release and collision system. This also works when a
weapon removes the last supporting cell outright. Release adds
no launch impulse. Loose bodies move, hit tanks and can dislodge
road material through the existing landing model.

This is a small-deflection, static estimate of gravity loading.
The one-break limit controls cost. The timing of a crack is
therefore discrete, and very high energy estimates on the last
thin connection are approximate. Impacts use the existing wave
model. The gravity calculation covers attached rock above this
road only. It does not continue solving internal stresses inside
a detached block. Ordinary matches are unchanged.

## Verification

All nine native runs repeated byte for byte. Material accounting
and both laser budgets passed throughout. The offline player
matched 4,320 ticks across 49 fields, with tank coordinates within
four micrometres. Keyboard input reproduced each run. The extra
timing comparison matched 1,804 samples, including the position
of the released block within five micrometres.

On the workstation, repeated native steps at the laser release,
cannon release and early driver's landing had median elapsed
times of 4.16, 4.89 and 14.04 ms respectively, with 40 samples
per case. The repeat WebAssembly run took 2.25 ms at the median
and 5.01 ms at the 95th percentile. Two of 4,320 steps exceeded
16.67 ms, with a maximum of 31.28 ms. These times exclude drawing.
Device timing remains open.

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_fault
cargo test --locked --profile ci -p scenario-spacewars --lib -- siege::fault
SPACEWARS_ORBITAL_SIEGE=fault cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

Use `fault-high` for the taller hill. The native client starts
in manual play. **T** switches the tank weapon. The offline player,
films and raw evidence stay on the workstation.
