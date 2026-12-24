# Orbital Flexure

Fire once at **9.67°** and watch the bottom of the pile. The biggest
push lands on the right. The first crack opens 2.5 metres to its left,
on the underside of the floor. For nearly another second, the floor
still holds. Then the whole nine-metre span comes down.

This local Terrain Lab experiment builds on
[Orbital Creep](orbital-creep.md). Both versions let impacts break
rock and let settled blocks grind each other into dust. **Flexure**
also lets the weight of the pile damage an intact floor. The new rule
runs only in the selected lab. Ordinary matches keep their existing
physics.

## Watch and play

**orbital-flexure.mp4** runs two simulations side by side with identical
inputs. The dashed square on the left marks the spot being studied on
the right. The graph below each view tracks how much rock is in the
lower chamber.

Open **orbital-flexure.html** offline. Select **The delayed collapse**
and choose **Run demo**. Press **L** or tap **Break** after the shot has
played. Step with **.** to see one clod come loose. Press **L** again
to jump to just before the mass below the floor passes one tonne.
Drag **View tick** to inspect any recorded tick. **Latest** returns to
the live simulation.

- The orange arrows show downward contact forces along the floor.
  The two green arrows show the reactions at the banks. The curve
  plots bending moment. Its depth indicates leverage under the load,
  without moving the rock in the simulation.
- The square marks the underside cell closest to failure relative to
  its remaining strength. **Bend** gives the tensile stress there and
  **Cell** shows durability. **At break** keeps the last reading after
  the cell drops. From then on the coloured joints show which pieces
  still support each other.
- **Below** counts moving rock cells and full-size clods with centres
  inside the shaft below the original underside. It excludes solid
  terrain in the planet and the individual grains counted in **Fines**.
  A piece leaving the shaft can bring the reading back down.
- Try **8.33°** in the last scene. One clod drops out of the thin
  floor and the rest holds through six seconds. Raise the gun to **9°**
  and 40.25 tonnes end up below. Choose **Creep** to repeat the same
  aim under the previous rule. **F** replays, **P** pauses, **G**
  changes the view. **B**, **N** and **M** inspect shell, landing and
  block impacts when available.
- **R** resets for manual play. Drive with **A/D**, release to brake,
  pan with **←/→**, set power with **↑/↓** and fire with **Space**.
  **J** changes weapons, **E** switches the route brake and **Tab**
  changes seats. **2P** uses the
  [shared keyboard controls](orbital-fracture.md#offline-controls).

## One shot, three outcomes

Seed 7, 90 settling ticks and a single 48 m/s round on tick 61.
Each comparison runs to tick 360 at 60 Hz. All three Creep controls
have zero tonnes below the floor at that point.

| Floor and aim | First damage from bending | First clod released | First floor joint lost | Below at 6 s |
| --- | ---: | ---: | ---: | ---: |
| 1 m, 5° | 200 | 280 | 325 | 12.75 t |
| 2 m with weak bedding, 8.33° | 241 | 333 | — | 0.25 t |
| 1 m, 9.67° | 154 | 226 | 282 | 39.50 t |

**After the fall** follows a 30.75-tonne column released on tick 76.
The floor stays up long enough to catch it. Only after the pile settles
does the underside start to fail. The first support lets go 45 ticks
after the first clod.

**One missing piece** isolates the role of material. With the same shot
on solid and layered two-metre floors, both carry identical loads at tick
240. The stress at the underside is 1.25 MPa. The solid floor has a
2 MPa limit and takes no bending damage through tick 360. The weak layer
starts at 1 MPa. A 250 kg clod falls out and the new joints hold.

**The delayed collapse** puts about 345 kN on the floor at the break.
The two banks carry about 182 and 163 kN. The heaviest contact column is
at x = 0 m. The underside cell at x = −2.5 m has one point left on tick
225. It drops on the next tick. The six joints carry the remaining
8.75 tonnes of floor and the pile above it until the first release.
The fall then frees the rest of the span.

## How pressure reaches the underside

1. Read solver contacts on the planet chunks along the top of the floor.
   Count blocks, clods and fine grains touching that face. Loads inside
   the pile already reach the bottom through the physics solver.
   Use the planet frame, including its rotation. Retain contacts within
   8 cm of the face, moving at most 0.5 m/s relative to the planet,
   with a downward normal component of at least 0.75. Project the final
   normal impulse onto this axis and divide by the time step to get kN.
   This excludes warm starting and can undercount steps split by
   continuous collision detection.
2. Require 12 consecutive loaded samples (0.2 s). Drop the heaviest and
   lightest complete readings and average the other ten. Keeping each
   reading together preserves the distribution along the floor. The
   contact budget counts up to 8,192 pairs, manifolds and solver points
   per step. Exhaustion discards the whole reading. A missing reading or
   changed planet revision before commit clears the window and fractional
   wear. Durability already lost stays lost.
3. Treat the intact span as a simply supported beam with 18 half-metre
   columns, a 0.4 m rock slice and the actual floor height. Balance the
   forces and moments at the banks. Sum the moments of forces to the
   left of each column centre and divide by the section modulus to get
   tensile stress in kPa. Only the column with the highest stress
   relative to its limit can take damage in that step.
4. The experimental limit starts at 20% of reference rock strength,
   or 10% in the weak layer. It falls linearly to half that value as
   durability approaches zero. Take the lower of current and filtered
   stress at that column. Every full multiple of the limit above the
   threshold costs 60 points per second, up to 120. Commit whole points
   in batches of at least five or when the cell can fail.
5. Use the existing terrain damage edit and check capacity before
   releasing any material. The clod inherits the motion of the floor.
   No second blast or scripted fall is applied. The intact beam stops
   at the first opening. The existing ledge survey, joint loads and
   collisions decide whether the surviving pieces stay up.

This is a model of extra load on one rectangular span. It requires both
banks and every cell of the floor to be present. It omits the intact
floor's own weight, horizontal shear, arbitrary arches and stress paths
through neighbouring walls. The overlay shows the model's calculated
moments. The solid grid stays rigid until pieces separate.

## Checks and limits

The sweep repeats all 22 elevations on four floors. Over six seconds, bending
released a clod in 19 of the 88 runs. Four of those went on to put
more than one tonne below the floor. Direct breakthroughs from
landings can also open the chamber. The table counts bending alone.

| Floor | Damage without release | Clod released by bending | No bending damage |
| --- | ---: | ---: | ---: |
| 1 m | 0 | 15 | 7 |
| 2 m solid | 1 | 0 | 21 |
| 2 m with weak bedding | 10 | 4 | 8 |
| 2.5 m with weak bedding | 7 | 0 | 15 |

All 88 runs balanced their material. There were 58 stale readings
across the runs, no exhausted contact budgets and no refused floor
edits. The earlier 16 demonstrations reproduced their saved results
byte for byte. The native and browser simulations agreed on the
recorded measurements at all 2,160 ticks of the six comparisons and
on all 22 measured endpoints for the adjustable scene.

With the same single shots and no further input through **30 seconds**,
the first and third Flexure runs had 39.00 and 40.50 tonnes below the
original floor. All six joints on the layered floor still held. None of
the three Creep controls had any mass below the line at that point.

Separate 30-second runs with driving and repeated weapons kept their
material balances on both platforms. The existing limit of 384 fine
grains still matters. In the third browser run the loose-rock crush
rule deferred 584 attempts to release grains. Those are retries, often
against the same cells. No floor edit was refused. Long runs are
checked independently on each platform.

## Workstation timing

Each native measurement steps from a clone of the state just before
the first clod drops in Flexure. The comparison uses the same tick
in Creep. The two rules alternate order. Four warmups and 40 timed
steps per rule per scene give 240 retained measurements. These include
the cost of creating the clod and the new jointed floor.

| Tick | Creep median | Flexure median | Creep / Flexure median thread CPU |
| ---: | ---: | ---: | ---: |
| 280 | 3.83 ms | 6.37 ms | 3.70 / 6.00 ms |
| 333 | 11.38 ms | 13.34 ms | 11.16 / 12.82 ms |
| 226 | 11.12 ms | 13.26 ms | 10.02 / 12.64 ms |

On the busy workstation 21 of 240 steps exceeded 16.67 ms elapsed,
11 of those under Flexure. All 240 stayed below that threshold on
the calling thread's CPU clock. Node running the six WebAssembly
demonstrations took 7.31 ms at the median and 38.99 ms at the 95th
percentile, with 345 of 2,160 steps over that threshold elapsed and
38 over it in thread CPU time. These measurements exclude drawing
and recording. Pi timing remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_flexure
cargo test --locked --profile ci -p scenario-spacewars --lib -- terrain::fracture::flexure
SPACEWARS_ORBITAL_SIEGE=flexure cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The native client defaults to the thin floor in this experiment.
Other settings are `flexure-solid`, `flexure-layered` and
`flexure-thick`. Use **Num 4/6** to drive. Hold **PageDown** with
**4/6** to pan or **8/5** to adjust power. **Home** fires, **T**
changes weapons and **R** resets. The client reports stress,
remaining durability, the break tick and mass below. The annotated
comparison and history controls are in the offline player.
