# The Seam

Fire once at the thin sandstone wall between the pool and the red clay.
The shell leaves a notch. Water reaches the exposed clay, the support
weakens and the weight of the orange tank helps pull the ledge apart.
Drive the tank toward the support and see how much time you can buy.

## Take the shot

Choose **Seam** after [Flooded Quarry](flooded-quarry.md) in the
[Scorched terrain trial](scorched-terrain-trial.md), or launch it directly.

```sh
SPACEWARS_SCORCHED_TRIAL=seam cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
cargo run --locked --profile ci -p scenario-scorched-earth --example seam_trial
```

Let both tanks settle. Leave P1 at **6° and 22 m/s**. Tap **Space** once.
Watch the mint marks under the lip. They follow the exposed clay faces
in contact with water. Gold indicates tension, blue compression and red
a load above the local strength.

- **Tab + K** or a click on the formation name restarts with the next
  support. **T** repeats the current formation. **V** goes to
  [Under Pressure](quarry-press.md).
- Release the drive keys before tapping **Tab** to change tanks. Drive
  with **A / D**, aim with **Left / Right** and adjust shell speed with
  **Up / Down**. **J** switches the selected tank to a cutting laser
  and back. Both tanks start with shells.
- For the driving run, tap **Tab** just after the shot hits. Hold **A**
  for about 2½ seconds. Let go and watch the clay for another half minute.
  Human timing can change the result. The example repeats the exact inputs.

## In the offline player

Choose **Dry clay** to run the first comparison. Each side runs a separate
simulation. Both tanks on the right start at the same positions as on the
left. The three speeds change the flight path as well as the energy.

| Comparison | What changes on the right | What to watch |
| --- | --- | --- |
| Dry clay | The water stays in storage. | Does the notch keep growing? |
| Sandstone | The clay layer becomes sandstone. | Count the cells blasted loose at 22 m/s. |
| Bedrock | The support becomes bedrock. | Compare the scar with the one in clay. |
| Drive P2 | Both supports are wet clay. Only the right tank moves inward. | Follow both falls and the water that comes after them. |

Press **F** to pause one second before the parked ledge breaks. Set
the rate to **¼×**, then press **P** to run or **.** to step one tick.
In Drive P2, press **F** again for the second break. **H** toggles
overlays. **S** toggles split view. **B** switches sides and **Z** zooms.
**G** starts a comparison or hands you the selected run while it plays.
**R** returns to manual play on wet clay. To try your own escape, start
a comparison and tap **Tab** after impact to take over P2 on the left.

The gauges start with peak stress divided by remaining strength. The white
mark is the limit. After a break the gauges show the largest free slab
observed so far. If water reaches a fallen tank in the driving comparison,
they show the fraction of each hull underwater. **Blasted**, **Washed**
and **Crumbled** count cells lost to the shot, water and sustained load,
respectively. The timing cues control the camera and pause button only.

## What happened

The example settles for 90 ticks before firing, then counts ticks from
one at 60 Hz. At 22 m/s the shell hit at tick 41. Water touched clay at
42. The load broke a damaged cell at 50, before water took its first
durability points at 52. The wet and dry runs started with the same
impact at (−0.25, −0.686) m and the same damage to the wall. On the dry
side the crack stopped after one cell. On the wet side 17 cells gave way
under load by the time the 33.75 t slab broke free at tick 571.

| Support at 22 m/s | Cells blasted loose | Fracture work | Washed / crumbled in 20 s | P2 at 20 s |
| --- | ---: | ---: | ---: | --- |
| Wet clay | 28 | 128.30 kJ | 13 / 17 | Under the slab |
| Dry clay | 28 | 128.30 kJ | 0 / 1 | On the ledge |
| Sandstone | 25 | 136.19 kJ | 0 / 1 | On the ledge |
| Bedrock | 21 | 143.97 kJ | 0 / 0 | On the ledge |

All four shots brought 1,076.51 kJ of work. The counts cover the whole
hit, including the facing and cap. At 20 m/s the shot passes through
water in the wet runs, so the dry hit is about 3 cm lower. At 26 m/s
the shot catches the cap above the pool. The wet shelf failed first
with the lowest of these three speeds.

### Moving the load

The driving comparison runs for 40 seconds. The right run selects P2 on
tick 71 and applies left drive on ticks 72 through 221. At 22 m/s the
tank moves from x = 11.0 m to about 4.8 m. At 20 seconds all three
driven tanks were still on their shelves. All three shelves went on to
break as water kept weakening the seam.

| Shot speed | Parked break | Driven break | Extra time | Largest slab, parked / driven |
| ---: | ---: | ---: | ---: | ---: |
| 20 m/s | 6.95 s | 24.73 s | 17.78 s | 38.00 / 39.75 t |
| 22 m/s | 9.52 s | 24.97 s | 15.45 s | 33.75 / 34.75 t |
| 26 m/s | 18.82 s | 35.75 s | 16.93 s | 32.25 / 32.75 t |

For the 22 m/s run, selecting P2 at tick 406 instead delayed the break
only to 16.02 s. A separate test held the entire damaged field fixed
at tick 70 and measured it with the wheel contacts from before and after
the drive. Both sets carried 33.02 t. Peak stress fell from 89% to 29%
of local strength. The worst location changed. This isolates the effect
of leverage. The exact extra time also depends on settling, water flow
and [solver sensitivity](flooded-quarry.md#what-changes-when-you-drive).

At 20 seconds the parked tank lay upside down at about 167°, with its
hull on the floor and one wheel against the slab. In two separate
five-second attempts neither direction of drive moved it free. Its
frame remained intact and it had 99.12 HP. The shared tank rules can
crush a braced tank under a hard blow. Here the slab tipped over the
tank and trapped it. By 40 seconds water covered 78% of that hull and
27% of the other. The driven tank ended upright with 99.31 HP.

## What the model represents

The 14.5 m sandstone shelf sits on a 5.5 m wide, 2.5 m high layer behind
a 0.5 m facing. A 12 m wide pool holds 24 m³ and a second 24 m³ stays
in storage. Dry clay keeps all 48 m³ in storage. The water launcher is
off throughout. The ground pulls at 18 m/s². Each half-metre square of
any stratum weighs 0.25 t.

- Clay, sandstone and bedrock start with 55, 100 and 240 durability
  points. Each point costs the same fracture work. The laser removes
  up to five points per pulse and shows the percentage left. Clay also
  has lower resistance to bending. These are experimental strengths.
- Water occupies the lowest open part of each column under the roof.
  For an open, wet cell the trial checks the clay to either side and
  below. A fully covered face loses eight points per second in still
  water, rising to twenty at 3 m/s. Partial coverage scales the rate.
  Each touched cell accumulates its share while wet. One cell can spend
  up to four points per tick. The [support calculation](quarry-stress.md)
  then uses the strength left in the actual terrain.
- A cut can free a whole moving slab. The fine pool holds 384 packets
  of 1/16 cell each. Once full, a quiet failure can leave a whole clod.
  If even that cannot fit, the cell stays in place for a later attempt.
  The audit counts each material across fixed cells, slabs, clods and
  fine packets, including what settles back into the ground.
- The water model has one surface per column. It cannot trap air or
  simulate pressure inside a sealed crack. Only exposed fixed clay
  weathers. The load calculation uses supported wheel weight and the
  rock above each section. It does not model pore pressure or a full
  three-dimensional stress field.

The example uses modes 0–3 for the four supports in order, then repeats
wet clay for 40 seconds parked (0) and driven (4). **Drop** records the
first tick when cumulative detached mass exceeds 5 t. **Fall** records
the first time P2's centre passes below y = 0. A zero tick means that
event did not occur during the run.

## Checks

All 18 native cases kept 9,754 whole cells' worth of solid material
(2,438.5 t) and 48 m³ of water. No release or force sample was refused.
The browser matched 29 measurements per side in 12 paired runs within
0.0001. The earlier 18 Breaking Point, 12 Cascade and 12 Flooded Quarry
results reproduced exactly. The trial is opt-in. Ordinary duels, Clock
and Spacewars keep their current terrain.

In headless Chrome on the workstation, a single wet-clay simulation
averaged 0.22 ms per idle tick and 3.03 ms with the 22 m/s shot. The
95th percentile with the shot was 4.60 ms. These figures cover three
runs of 1,200 ticks each after warm-up, without drawing. Split view
runs two simulations and draws both. Raspberry Pi timing remains open.
