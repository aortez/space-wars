# Orbital Breakthrough

Start **The second impact** in the offline player. Watch the lowest
tilted block as it approaches the floor. It weighs 1.75 tonnes. The
tank fired more than a second ago. This time the block itself opens
a hole, and the weight of the rubble finishes breaking the floor.

This local Terrain Lab experiment takes the falling rock from
[Orbital Aftershock](orbital-aftershock.md) and lets it send a new
[stress wave](orbital-shock.md) through the ground. The new response
runs only in the live shafts. The fixed control keeps the existing
collision and block chipping rules. Ordinary matches are unchanged.

## Watch and play

Open **orbital-breakthrough.html** in a browser or watch the three
pairs side by side in **orbital-breakthrough.mp4**. Each shot uses
the real tank, gun, rotating planet and material solver.

- Select an encounter, then a variant. **F** repeats the run. On the
  last site, move the aim slider and choose **Try it**. Each step
  pans the barrel for one extra tick.
- **Shell** or **B** shows the last pulse from a shot into the planet.
  **Landing** or **N** shows the strongest recorded landing pulse so
  far. The white ring marks the contact cell. Orange shows compression
  and blue shows tension. Each replay runs for 24 samples spanning
  8.49 ms in the rock. Drag the slider or press **.** to step.
  The demos pause for the shell and the first landing pulse of at
  least 40 kJ. This threshold only affects playback.
- **G** cycles between following the fall, viewing the entire shaft
  and watching the floor. **P** pauses. Drag **View tick** through
  the recorded demo, then press **.** to go forward a tick or
  **Latest** to return. Check ticks 138 through 144 on the live
  floor. At the end of the demo, play restarts the sequence.
- **R** resets for manual play. Drive with **A/D**, release to
  brake, pan with **←/→**, set power with **↑/↓** and fire with
  **Space**. **J** swaps weapons, **E** switches the route brake and
  **Tab** switches seats. **2P** uses the
  [shared controls](orbital-fracture.md#offline-controls).

**Shot** gives the work delivered by the last round. **Peak** is
the strongest landing pulse so far. **Opened** counts cells removed
by landing pulses anywhere on the planet, including the shaft walls.
The falling blocks can also chip independently.

**Below** measures the mass of moving rock sections and full-size
clods whose cell centres are currently below the dashed line, within
the original shaft width. The line marks the underside of the intact
floor. A quarter tonne is one half-metre cell. The reading can go
down again when rock bounces or jams. It excludes fines and material
still in the planet field. The film graphs this reading over time.
The red tick marks the first release of a supported section.

## What a single shot does

All six runs use seed 7, 90 settling ticks and six seconds at 60 Hz.
The tank starts at 5°, brakes and raises the gun. It fires once at
48 m/s on tick 61. The round hits on tick 66. Below the original hill
is a nine-metre-wide shaft, a rock floor and another six metres of air.

| Floor | Aim | Peak landing work | Cells opened | First joint release | Mass below at 6 s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Fixed, 1 m | 17.67° | — | — | — | 0 t |
| Live, 1 m | 17.67° | 64.0 kJ | 16 | 142 | 43.50 t |
| Solid, 2 m | 16.33° | 76.2 kJ | 11 | — | 0 t |
| Weak bottom layer, 2 m | 16.33° | 76.2 kJ | 28 | 143 | 45.25 t |
| Weak bottom layer, 2.5 m | 17.00° | 90.6 kJ | 20 | 164 | 0.25 t |
| Weak bottom layer, 2.5 m | 17.67° | 68.4 kJ | 23 | 142 | 48.00 t |

**The second impact.** The opening round frees 29 tonnes of solid
rock in each shaft. The planet fields still match through tick 138.
The block reaches the floor at 18.46 m/s along the contact normal
and rebounds at 2.10 m/s. On tick 139 the pulse breaks four cells
into two clods and 32 fines. Two ledges weighing 4.75 and 3.25
tonnes lose their supports on ticks 142 and 143. Subsequent impacts
also chip the walls and bottom of the lower chamber. This is how
more mass can end up below the line than the shot initially released.

**The hidden seam.** Replace the bottom half metre of the two-metre
floor with a weak layer. Both versions have the same shape, mass and
stiffness. The same block lands in the same place at 20.23 m/s.
Both floors crack. Solid rock carries the load for the rest of the
run. In the other shaft, 17 seam cells open on tick 139. The last
support for 12.25 tonnes gives way four ticks later.

**The jammed slab.** Keep the weak layer and add half a metre of
rock above it. One tick of aim changes how the rubble arrives.
At 17.00°, the larger pulse frees 17.5 tonnes of floor, which
wedges between the walls. At 17.67°, the smaller pulse opens a
path to the lower chamber. A disconnected floor can still catch
almost everything above it.

## How impact work reaches the ground

1. Reuse the motion captured for fragment chipping. At the contact,
   compute the incoming velocity of each surface from its translation
   and spin. For the planet, use the prescribed motion for this step.
   Measure the outgoing motion after the solver responds.
2. Consider approaching fragment contacts with the planet above
   2 m/s along the normal. The fragment must be eligible for chipping
   and the solver must have applied a positive normal impulse. For
   each convex pair, multiply half the impulse by the approach speed
   minus the rebound speed. Cap the result by the fragment's loss of
   translational and rotational kinetic energy in the planet frame.
   Ignore nonpositive results. This estimates contact work from one
   step. Other simultaneous contacts can influence the estimate.
3. Keep the strongest eligible pair from the first 512 contacts.
   Give the ground half the estimated loss. This split and the speed
   threshold are experimental settings. The solver already handled
   the bounce. Chipping on the falling side keeps its existing rule
   and cooldown. The new pulse applies no extra impulse to that body.
4. Queue the ground contact in planet coordinates. At the next
   material update, process shell hits first. Discard the queued
   landing if the planet field has changed. Otherwise reuse the
   existing pulse solver, release checks and grain launch budget.
   A refused release spends no work on breaking or ejecting cells.
   Each queued contact is consumed once.
5. The survey finds hanging ledges or a bridge in the newly exposed
   rock. Each joint carries the surviving face. Gravity, collisions
   and bending determine the next break. The next falling section
   can deliver another pulse to the planet.

## Limits and verification

Only impacts from rigid terrain fragments into the planet can start
a landing wave. A loose clod, a fine grain or a collision between
two moving blocks cannot start one. Multiple simultaneous contacts
can yield a single pulse per tick. The wave sees the shape as it was
when the pulse started. A later impact sees the new cuts.

The native and browser builds agreed at 216 checkpoints and on the
measured endpoints for all 22 aim settings. Eleven earlier examples
reproduced their saved output byte for byte. The six matched runs
kept all 19,271 cell equivalents. Three longer mixed-control runs of
1,800 ticks per target filled the 384-grain fine pool, with no
refused releases or missing material. The long runs diverged between
targets, including the number of hits. They check capacity and
accounting.

In a warmed workstation run the browser physics took 5.04 ms at
the median and 8.59 ms at the 95th percentile over 2,160 ticks in
Node. The five live floor impacts took 14.39 to 23.98 ms each.
Five ticks exceeded the 16.67 ms budget for 60 Hz. A separate run
had three over budget. These measurements exclude drawing, history
capture, diagnostics and startup. Pi timing remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_breakthrough
cargo test --locked --profile ci -p scenario-spacewars --lib -- terrain::fracture::tests::breakthrough
cargo test --locked --profile ci -p engine-rapier --lib -- terrain::loose::impact::tests
SPACEWARS_ORBITAL_SIEGE=breakthrough cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The native view opens on the live one-metre floor. The other settings
are `breakthrough-fixed`, `breakthrough-solid`, `breakthrough-layered`
and `breakthrough-thick`. Use **Num 4/6** to drive. Hold **PageDown**
with **4/6** to aim or **8/5** to change power. **Home** fires, **T**
changes weapons and **R** resets. The browser player includes the
timed comparisons, history and pulse viewers.

[Orbital Collision](orbital-collision.md) lets two moving blocks
break each other before they reach the floor. The first comparison
uses the same shot and solid two-metre floor as this experiment.
