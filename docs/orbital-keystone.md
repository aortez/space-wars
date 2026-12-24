# Orbital Keystone

Choose **A cut through the wall** and shoot at **9.67°**. The roof
rests on a narrow pier between two tunnels. The pier breaks in both
runs. With both walls attached, the roof stays up. With a half-metre
cut along the left wall, the roof falls into the left tunnel and
leaves the right one open.

This is an opt-in Terrain Lab experiment. It extends
[Orbital Flexure](orbital-flexure.md) to stepped vaults, pillars and
partly excavated walls. Ordinary matches and the earlier experiments
keep their existing rules.

## Watch and play

**orbital-keystone.mp4** compares the same controls in two independent
simulations. Each scene lasts 20 seconds. Jump to **0:40** for the
wall cut. The cuts are part of the starting terrain. The failures,
falling pieces and new contacts come from the simulation.

Open **orbital-keystone.html** offline. Choose a scene, then **Run demo**
or **F**. Choose either roof in the side panel to repeat the shot. In the
third scene change the elevation and choose **Try it**. At **9°** the
shot also releases a 26.25-tonne upper shelf. At **10.33°** the cut
roof loses the pier and drops more than ten tonnes below the line.

- **H** or **Stress** toggles the overlay. Orange shows compression,
  blue shows tension and brighter colour means more stress relative
  to the local limit. Each short stroke follows the most stressed
  connection at that cell. The outlined square marks the cell at
  greatest risk. **Cell** gives its remaining durability.
- Pale arrows mark the downward contact loads. Green arrows give
  the directions of the support forces. Their labels show the
  vertical components rounded to whole kN. **At break** retains
  the last stress reading. The stress colours disappear as the
  physical joints take over.
- **Below** weighs blocks and full-size clods inside the shaft with
  centres below the dashed line. That line is three metres below
  the underside of the central roof, halfway down the chamber.
  This keeps the lower edges of the arch out of the reading when
  they become movable panels. **Fines** counts individual grains
  throughout the scene. These grains stay out of the tonnage.
- After a run, press **L** or **Break** to inspect the last tick
  before a stress failure. Press **.** to step through it. When a
  larger fall follows, press **L** again to jump just before the
  reading passes one tonne. Drag **View tick** to inspect recorded
  poses. **Latest** returns to the current state.
- **P** pauses, **G** changes views and **B**, **N** and **M**
  inspect recorded shell, landing and block impacts. **R** resets
  for manual play. Use **A/D** for the motor, **←/→** to pan,
  **↑/↓** for power, **Space** to fire and **J** to switch weapons.
  **E** switches the route brake and **Tab** changes seats.
  **2P** uses the [shared keyboard](orbital-fracture.md#offline-controls).

## Three shots

Seed 7, 90 settling ticks, one 48 m/s round fired on tick 61.
Each run lasts eight seconds at 60 Hz. The numbers below refer to
failure of the lower structure under sustained load. Block impacts
and wear in the pile are separate events.

| Roof | Aim | First cell lost | First roof section free | Below at 8 s |
| --- | ---: | ---: | ---: | ---: |
| Stepped vault | 12.33° | — | — | 0 t |
| Flat | 12.33° | 250 | 289 | 24.25 t |
| Whole pier | 14.33° | — | — | 0 t |
| Notched pier | 14.33° | 230 | — | 0 t |
| Notched pier, both walls | 9.67° | 285 | — | 0 t |
| Notched pier, left wall cut | 9.67° | 212 | 228 | 10.25 t |

**Where the weight goes.** Both roofs are a metre thick at the
centre. The stepped vault has 18 extra cells near the walls. It
develops horizontal thrust against them. The flat roof cracks in
tension at the top of the left support. It takes another 39 ticks
for the first roof section to fall free.

**A single missing stone.** Excavating a 250 kg cell leaves half the
width of a soft course near the top of the pier. Each shot dislodges
27.75 tonnes at impact. In the first eight seconds, only the narrow
neck crushes. It breaks into 16 grains that roll down the pier.
Both walls remain attached.

**A cut through the wall.** Both piers have the notch. Four more
cells are missing along the left wall in the second run. At tick 211
the first pier carries 146 of 264 kN. The second carries 291 of
317 kN. It fails one tick later. After 16 more ticks, 8.75 tonnes
of roof come loose. The lower chamber fills on one side.

## The same load on different shapes

Changing the terrain can change the impact and the resulting pile.
To isolate shape, a second calculation applied a uniform **180 kN**
to each roof, 10 kN per top cell. This uses the original rock geometry
and leaves the game state untouched.

| Structure | Left wall | Pier base | Right wall |
| --- | ---: | ---: | ---: |
| Flat | 90.0 kN | 0 | 90.0 kN |
| Stepped vault | 90.0 kN | 0 | 90.0 kN |
| Whole pier | 48.55 kN | 82.90 kN | 48.55 kN |
| Notched pier | 47.2 kN | 78.3 kN | 54.5 kN |
| Notched pier, left wall cut | 0 | 161.1 kN | 18.9 kN |

The first two vertical results are identical. The vault also pushes
outward with about 22 kN on each wall. The flat roof has essentially
zero horizontal reaction. In the tunnels, removing just one cell
slightly reduces the total force on the pier. That force now crosses
a narrower section. Cutting the wall then more than doubles the
force on that weakened pier.

## How the rock carries weight

1. Sample the moving rock, clods and fines resting on the upper
   face. Use the same planet-relative speed limit, 12-tick window
   and trimmed average as [Flexure](orbital-flexure.md#how-pressure-reaches-the-underside).
   These contacts already convey the forces within the pile.
2. Read occupied cells below this face. Connect neighbours only
   across shared faces, including contacts with the rock at the two
   walls and chamber base. A cut in a wall removes its connections.
   Each occupied cell has two translations and a rotation. Each
   connection transmits axial force, shear and bending moment.
3. Solve a static plane frame in the rotating terrain coordinates.
   Each link spans half a metre, with a half-metre section height
   and the terrain solver's 0.4 m depth. The trial uses reference
   rock stiffness, a Poisson ratio of 0.25 and a rectangular shear
   factor of 5/6. Reuse the banded Cholesky factor while the rock
   geometry is unchanged. Reject a singular solve. A free island
   gets no artificial support.
4. At each shared face, combine the axial stress with the bending
   stress at both edges. Compare tension and compression separately.
   Trial limits are 2 and 6 MPa in rock, 0.35 and 0.60 MPa in the weak
   course. The limit at each cell falls to half as durability runs
   out. Only the cell with the greatest stress relative to its limit
   can lose strength. Require both the filtered load and the current
   load to overload the same face in the same direction.
5. Apply the existing durability rate and capacity checks. A tension
   failure releases a clod. Under compression, the existing abrasion
   path makes 16 grains with no added kick. If the material cannot
   be admitted, the cell keeps its strength. After the first opening
   the ordinary ledge survey, joints, gravity and collisions decide
   what happens to the remaining rock.

The model covers the added vertical load on an intact upper surface
within one surveyed chamber. It omits the solid rock's own weight
before release, horizontal contact loads and independent shear
failure. Neighbouring rock outside the chamber acts as a fixed
support. The calculated deflections serve to estimate forces. They
do not move the terrain grid. Flying rock and the newly jointed
pieces use the normal rigid-body simulation.

## How often does the roof fall?

I tried 22 elevations from 5° to 19° on each shape with the same
seed and firing time. The first three counts partition each set
of eight-second runs. The last counts a subset of the failures
where more than one tonne passed below the line after the break.

| Shape | No wear | Wear only | Cell lost | Over 1 t below |
| --- | ---: | ---: | ---: | ---: |
| Flat | 7 | 0 | 15 | 4 |
| Stepped vault | 17 | 3 | 2 | 0 |
| Whole pier | 12 | 7 | 3 | 0 |
| Notched pier | 9 | 0 | 13 | 0 |
| Gap across the pier | 8 | 10 | 4 | 0 |
| Notched pier, left wall cut | 8 | 0 | 14 | 10 |

A stone broke in 51 of the 132 shots. Only 14 also crossed the
one-tonne mark. The gap removes the entire weak course, leaving
the walls to carry the roof from the start. These counts describe
this hillside and shot selection.

I left the six filmed shots running for 30 seconds without touching
the controls. The whole pier at 14.33° first took damage at tick
497 and lost a stone at tick 851 (14.18 s). Both tunnels stayed
clear below the line. The vault still showed no wear. The flat roof
ended at 25 t below the line and the cut wall at 10.5 t.

## Checks and timing

- A separate dense frame calculation checked all 1,021 live load
  readings in the film. Support reactions agreed within 0.00003 kN
  and peak stress within 0.0007 kPa. This checks the calculation
  under the stated assumptions. The strengths still need playtesting.
- The 132 shots kept their initial material counts at every half-second
  check. The solver skipped 69 stale readings. No floor edit exceeded
  its budget or failed admission. Longer mixed-weapon tests did fill
  the 384-grain pool. Some attempts to crush loose rock then had
  to wait. Material counts still balanced.
- Native and WebAssembly measurements agreed across all 2,880
  recorded ticks and at the endpoints of all 22 aim settings for
  the cut wall. Seventeen earlier examples kept their exact output.
  The offline checks also exercised aiming, history, both seats,
  touch input and layouts from 390 to 1536 pixels wide.

For each pair I saved the simulation one tick before the right-hand
break, warmed each side four times and alternated 40 timed repetitions
per side. These workstation medians cover the full physics step,
including new grains or joints. The two sides have different piles,
so their difference cannot isolate the cost of the frame solver.

| Comparison | Tick | Left median | Right median |
| --- | ---: | ---: | ---: |
| Vault and flat roof | 250 | 7.69 ms | 8.81 ms |
| Whole and notched pier | 230 | 8.34 ms | 14.65 ms |
| Both walls and cut wall | 212 | 6.68 ms | 8.63 ms |

Four of the 240 elapsed samples exceeded 16.67 ms. All were within
that time on the thread CPU clock. For the six WebAssembly runs in
Node without drawing, the median was 7.79 ms and the 95th percentile
was 16.15 ms. Of 2,880 steps, 131 exceeded 16.67 ms elapsed and 19
exceeded it on the thread clock. These are workstation measurements
under load. Pi timing remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_keystone
cargo test --locked --profile ci -p scenario-spacewars --lib -- terrain::fracture::flexure
SPACEWARS_ORBITAL_SIEGE=keystone cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The native client opens the cut wall with `keystone` or
`keystone-undercut`. Other settings are `keystone-flat`,
`keystone-vault`, `keystone-pier`, `keystone-notched` and
`keystone-severed`. Use **Num 4/6** to drive. Hold **PageDown**
with **4/6** to pan or **8/5** to adjust power. **Home** fires,
**T** changes weapons and **R** resets. The native display shows
stress, durability, the break tick and mass below. Use the offline
player for the stress map and replay controls.
