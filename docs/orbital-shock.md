# Orbital Shock

Try **Drop the roof** in the local **orbital-shock.html**. Fire at
**13.00°**, then **12.33°**. Both rounds hit the same cell. The first
knocks a quarter tonne loose and leaves the roof hanging from one
shoulder. The second frees 28.25 tonnes. Watch the blocks tumble into
the hollow with the mint grains still riding on top.

This Terrain Lab experiment uses the rotating planet, tank, cannon
and loose material from [Orbital Fracture](orbital-fracture.md) and
[Orbital Rockfall](orbital-rockfall.md). It follows the movement
inside the hill from a real shell contact to the first motion of the
blocks. It runs only on the five shock test sites. Ordinary matches
and the [wheel and soil trials](orbital-soil.md) keep their previous
rules.

## Watch and play

The local **orbital-shock.mp4** shows the pairs side by side. Each
view runs its own copy of the simulation. The offline player lets you
try the same inputs one at a time, aim your own shot and take either
seat.

- Select a scene and click either variant to run it. **F** repeats
  the run. In **Drop the roof** adjust the aim and choose **Try it**.
  Each slider step holds the gun control for one more tick.
- On impact the demos slow down to show the pulse in the intact hill.
  The white ring marks the struck cell. Orange means compression and
  blue means tension. Brighter squares show stronger local deformation.
  The mint grains were on the crest before the shot.
- **P** pauses. Drag the pulse slider or press **.** to advance one
  sample. Outside the pulse, **.** steps one game tick. **Pulse replay**
  or **B** inspects the last recorded impact. **Exit replay** returns
  to the same game state. Manual shots leave playback up to you.
- **R** resets for manual play. Hold **A** to reverse and **D** to
  drive forward. Release to brake. **E** switches between direct drive
  and the route brake. The left and right arrows pan the barrel. Up
  and down change power. **J** changes weapons and **Space** fires.
  **Tab** changes seats. **2P** uses the
  [shared keyboard controls](orbital-fracture.md#offline-controls).

## What changes the outcome

Each run uses seed 7, 90 ticks of settling and 240 measured ticks at
60 Hz. The tank starts with a 5° elevation, holds its brake, raises
the barrel and fires on tick 61 at 48 m/s. Energy below is the share
delivered to the rock. Mass counts newly detached rigid bodies at
release. The separate clods and fines also remain in the world.

| Terrain | Elevation | Energy | Mint grains launched | Seam cells lost | Mass released |
| --- | ---: | ---: | ---: | ---: | ---: |
| Intact hill | 10.33° | 1,211 kJ | 13 of 16 | — | 0 t |
| Half-metre slot | 10.33° | 1,212 kJ | 0 of 16 | — | 0 t |
| Solid rock | 15.67° | 1,210 kJ | 5 of 16 | — | 0 t |
| Weak seam | 15.67° | 1,210 kJ | 5 of 16 | 23 | 27.00 t |
| Hollow bank | 13.00° | 839 kJ | 0 of 16 | 19 | 0.25 t |
| Hollow bank | 12.33° | 850 kJ | 0 of 16 | 23 | 28.25 t |

**Across the crest.** The shot enters the same cell in both hills.
The highest grain rises about 42 cm over intact rock. The slot ends
at the road, leaving a longer route through the base. During the
measured pulse no signal above the recording threshold reaches the
far half of the marked strip by that route. The crater still opens.

**A weak seam.** The occupied cells, contact energy and stiffness
match. The pulse reaches the crest in both hills. In one, the
half-metre seam opens and the freed slab takes 3.93 kJ of motion.
Rubble arrests it within about 10 cm. Breaking the connection and
making room for a fall are separate problems.

**Drop the roof.** One tick changes the gun angle by two thirds of
a degree. The two contact normals and delivered energies differ.
On the lower shot the last support fails. The released blocks take
10.64 kJ of motion, then gravity accelerates them. At four seconds
the original grains sit about 2.6 to 2.8 m below their starting height.
They went down with their support. None received an upward launch
from that pulse. Across the 27 slider positions, 20 shots freed more
than 20 tonnes. The result depends on the contact, so increasing
elevation can also leave the roof standing.

To isolate the cause, a test copies the first world just before
fracture. It holds the impact point, grain supports and planet pose
fixed and tries each measured contact normal at both energies. At
both 839 and 850 kJ, the steeper surface normal breaks 19 seam cells
and frees 0.25 t. The shallower normal breaks 23 and frees 28.25 t.
For this pair, changing how the blow enters the rock is enough to
bring the roof down.

## How the pulse works

1. A stopped round supplies the hit point, normal and energy in the
   struck body's frame. At a grazing corner the ordinary inward probe
   can miss the face. For a confirmed stop on this planet, eight
   directions within 2.5 cm of the hit give it a second chance to
   find actual material.
2. Half-metre cells weigh 0.25 t. The surface pulse runs on occupied
   neighbours with diagonal braces only across full squares. A
   supporting cell can push a resting grain and takes the opposite
   impulse. A gap carries no spring force. The extended solve covers
   a 61 by 61 cell window for 96 quarter-cell steps, about 8.49 ms or
   12 m of longitudinal travel in the reference rock.
3. Each of 24 samples keeps the strongest local spring response in
   four steps, with its sign and a simultaneous velocity sample.
   The display uses a logarithmic scale and omits magnitudes at or
   below 0.0001 kJ. These peaks occur at different times and cannot
   be summed for a damage budget.
4. The experimental seam keeps the density, stiffness and compression
   limit of rock. It uses 5% of rock's tensile strength and 1.2% of
   its separation cost. Pulverizing the material costs full price.
   These ratios are test settings. All cells compete for the same
   available work after grain launches.
5. The solver applies the resulting cuts together. Connectivity
   decides what leaves the planet. The hollow bank has staggered
   joints in its roof. Only disconnected material can split along
   them. The engine checks capacity before changing the field.
6. For each new block, the solver adds the momenta of its cells and
   their moments about its centre of mass at each sample. It keeps
   the most energetic coherent translation and spin for that block,
   then scales the whole set to at most 5% of the work remaining
   after fracture, clods, fines and grain launches. That motion adds
   to the block's inherited orbital velocity and spin.

## What the experiment leaves open

The pulse sees the intact shape throughout the 8.49 ms solve. The
next shot sees the new crater. A crack opening midway through a
pulse cannot redirect that same pulse yet. The hollow bank uses
predefined joints, and existing detached blocks still use the
shorter impact solve. A roof with a surviving connection can hang
indefinitely. There is no continuing test of that connection under
the weight it carries.

The pools allow 384 clods, 384 fine grains and 64 detached bodies.
None of the six demonstrations or 27 aim settings exceeded capacity.
Under mixed driving and fire for 1,800 ticks on each of three sites,
both builds kept the original material totals. The longer runs
diverged between targets. The browser held four releases on the
layered hill and one at the hollow bank. The latter needed 412 clods
with room for 294. The native runs had no refusals. These long runs
check accounting and capacity.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_shock
cargo test --locked --profile ci -p scenario-spacewars --lib -- terrain::fracture::tests::shock
SPACEWARS_ORBITAL_SIEGE=shock cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The native view opens on the hollow bank. The other settings are
`shock-bluff`, `shock-slot`, `shock-solid` and `shock-layer`. Use
**Num 4/6** to drive. Hold **PageDown** and use **4/6** to aim or
**8/5** to change power. **Home** fires, **T** changes weapons and
**R** resets. The offline player includes the pulse viewer and the
timed comparisons.

The native example and browser agreed at 144 checkpoints and on the
measured outcomes of all 27 elevations. Nine earlier examples
reproduced their saved output byte for byte. A warmed workstation
run of the browser build in Node took 2.36 ms at the median and
4.37 ms at the 95th percentile over 1,440 ticks. The six impact ticks
took 6.89 to 9.74 ms. This excludes startup, diagnostics and drawing.
Pi timing remains deferred.

[Orbital Aftershock](orbital-aftershock.md) continues the 13° hollow
bank shot and tests whether the remaining shoulder can carry the roof.
