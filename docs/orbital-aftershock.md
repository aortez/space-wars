# Orbital Aftershock

In **The last support**, run **Rigid bank**, then **Flexible bank**.
The same tank puts a round through the same seam. Both shots free a
quarter tonne of solid rock. Look at the far left of the hollow. In
the second run, the surviving shoulder bends under a 28.25 tonne roof.
It cracks seven ticks after impact and breaks four ticks later. The
tank has fired just once.

This local Terrain Lab experiment connects the travelling pulse from
[Orbital Shock](orbital-shock.md) to the moving, load-bearing rock from
[Orbital Load](orbital-load.md) and [Orbital Undercut](orbital-undercut.md).
The new rule runs only on the flexible test sites. Regular matches
and the original rigid bank keep their existing physics.

## Watch the load move

Open **orbital-aftershock.html** offline, or watch the three pairs
side by side in **orbital-aftershock.mp4**. The player starts on the
rigid control. Select a variant to run the demo. **F** runs it again.

- **P** pauses. Drag **View tick** back through the recorded demo.
  Use **.** to step forward and **Latest** to return. Review leaves
  the simulation at its most recent tick. At the end, play restarts
  the demo. Try tick 72 for the first crack on the flexible bank.
- The larger dot marks the **root**, the joint where the roof meets
  the bank. Green joints still have room to bend. Amber indicates
  reduced stiffness or high load. Red marks an overload. A broken
  joint disappears. The film plots the root's remaining stiffness.
- **Sag** measures the tip's drop relative to the rotating planet. It
  freezes when the first section comes free. **Held** counts solid
  tonnes connected to the bank by intact joints. A roof resting on
  a pier can read zero here.
- A blue arrow marks the strongest upward push from a clod against
  an attached section when it exceeds 0.25 kN·s. The reading is the
  upward component of a recorded contact impulse. Other contacts
  can carry part of the weight too.
- **B** opens the last planet impact. Drag the pulse slider or use
  **.** to inspect the 24 samples of compression and tension. Use
  **B** again to return. A hit on a moving section uses the shorter
  block impact calculation and leaves the planet replay available.
- **R** resets for manual play. Use **A/D** to reverse or drive
  forward, release to brake, **←/→** to pan, **↑/↓** for power,
  **Space** to fire and **J** to swap weapons. **E** switches the
  route brake. **Tab** changes seats. **2P** uses the
  [shared keyboard controls](orbital-fracture.md#offline-controls).

## Three controlled comparisons

All six runs use seed 7, 90 settling ticks and six seconds at 60 Hz.
The tank starts at 5°, holds its brake and fires at 48 m/s on tick
61. The player supplies the controls. The simulation decides the
contacts, cuts and breaks.

| Run | First bending crack | First joint breaks | Root breaks | Sag at first release | Held at 6 s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Rigid bank | — | — | — | — | Fixed terrain |
| Flexible bank | 72 | 76 | 76 | 40.0 cm | 0 t |
| West pier | 89 | 129 | 129 | 19.3 cm | 0 t |
| East pier | 250 | 256 | 256 | 33.8 cm | 0 t |
| Second shot at 15.67° | — | — | — | — | 26.25 t |
| Second shot at 16.33° | 189 | 191 | 203 | 7.9 cm | 0 t |

**The last support.** Both 13° shots deliver 839 kJ on tick 65.
Nineteen cells in the weak seam fail. On the flexible bank the 9.5 m
roof hangs from a damaged 1.5 m face with about 43% of its original
stiffness. The tip drops 40 cm before the root gives way. The five
sections stay joined to each other as the roof falls into the hollow.

**Move the pier.** Put ten cells back under the seam to form a
one-metre pier. Shift it east one cell, keeping the same gun inputs.
On tick 120 the strongest clod contact has moved half a metre. On
the west pier the root has only 16% stiffness left. On the east pier
it still has 51%. Look between ticks 240 and 250 as the clod slips
off the east pier. The upward contact goes away, the roof bends
farther and the shoulder cracks. The pier catches the loose roof in
both runs. The time from impact to root failure changes from 1.07 s
to 3.18 s.

**The second shot.** The opening shot at 19° leaves 29.25 tonnes
attached on tick 67. Starting on tick 77 the tank lowers the gun for
five ticks in one run and four in the other, then fires again on tick
180. The 1,104 kJ hit leaves 26.25 tonnes attached at six seconds.
The 1,042 kJ hit breaks the fourth joint first, releasing a 5.75 tonne
tip. The remaining 19.75 tonnes lose their connection 12 ticks later.
Change **Shot 2** and choose **Try it** to explore the angles between
5° and 19° in steps of two thirds of a degree.

## How a surviving roof becomes a moving body

1. The pulse runs against the intact shape and commits its cuts.
   Material already disconnected can split along the bank's dry
   joints. It receives no new links to the hillside.
2. Each newly opened cell starts a search in adjacent rock. The
   search follows shared faces over a void, including stepped
   shoulders and both lips of a notch. It uses the dominant local
   radial axis, at most eight cells of depth and 64 columns. The
   outer columns must account for every remaining attachment.
   An ambiguous edge, interior support or unmodelled vertical
   attachment leaves the shape in the planet field.
3. The survey groups the remaining cells into sections, normally
   four half-metre columns wide. A section extends past a fork
   until it can end at a single connected face. The solver checks
   the partition and capacity before moving the cells. Each new
   body inherits the planet's motion and experiences gravity and
   contact in the same physics world as the tank.
4. The shared rows supply the bending joints. For each pair of
   facing cells the weaker cell limits the usable height. The cube
   of the remaining height fraction caps the stiffness. If the
   energy stored in bending exceeds the joint's fracture threshold,
   the crack advances and reduces stiffness further. Old damage
   persists even if a clod props up the roof. At zero stiffness the
   link breaks. The supports have no countdown.
5. The gauges follow the largest roof by original mass. The solver
   tracks connected sections separately from completely free bodies.
   A broken link can leave the far end resting on other rubble.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_aftershock
cargo test --locked --profile ci -p scenario-spacewars --lib -- terrain::fracture::tests::aftershock
SPACEWARS_ORBITAL_SIEGE=aftershock cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The native client starts with manual controls. Use `aftershock-west`
or `aftershock-east` for the piers and `shock` for the rigid control.
Use **Num 4/6** to drive. Hold **PageDown** with **4/6** to aim or
**8/5** to change power. **Home** fires, **T** changes weapons and
**R** resets. The timed comparisons and replay tools are in the
offline player.

## Checks and limits

The survey starts after material opens. An untouched hill stays
rigid. The pulse cannot reroute around a crack that opens during
its own 8.49 ms calculation. Each section is rigid between joints.
The six-second runs measure the state at the end of that interval.
They cannot establish that a roof will hold indefinitely.

The native and browser builds agreed at 180 checkpoints. All 22
follow-up angles agreed on whether the root broke. At 13° the
browser broke it on tick 198 and native on tick 199. One cell
ended up as solid rock in the browser and as a clod in native.
Both builds conserved material. Ten earlier examples reproduced
their saved outputs byte for byte.

The pools allow 384 clods, 384 fines and 64 bodies. Three mixed
driving and firing runs of 1,800 ticks on each target reached the
fine grain limit and kept the original cell totals with no refused
releases. Long runs diverged between targets. These are accounting
checks, separate from the matched demonstrations.

A warmed workstation run of the browser physics in Node took
3.04 ms at the median and 5.78 ms at the 95th percentile over
2,160 ticks. The six opening impact ticks took 11.44 to 14.82 ms.
This excludes startup, snapshots, diagnostics and drawing.
Pi timing remains deferred.

[Orbital Breakthrough](orbital-breakthrough.md) follows the blocks
to the bottom of a shaft and measures the damage their landings cause.
