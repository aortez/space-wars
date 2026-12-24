# Orbital Quarry

In **One pulse more**, both tunnel lasers fire 79 times. One keeps
going for a single extra tick. The roof above it loses its last
connection to the left wall. A section comes loose almost a second
after the beam stops.

This is a local Terrain Lab experiment following
[Orbital Keystone](orbital-keystone.md). All six runs start with the
same two tunnels, two intact walls and a full pier. The cutter sits
in a recess beneath the left wall. The player can excavate either
support while the rubble from the tank shot is weighing on it.

## Play the cut

Open **orbital-quarry.html** offline. Select the third scene.

1. Choose **Take over**. The tank fires. The game pauses at tick 180,
   three seconds in, just as the cutter becomes yours.
2. Select **Wall** for a vertical cut or **Pier** for a 34° cut into
   the weak stone at the neck. The slider and the `[` and `]` keys
   give finer control. The dashed guide previews the direction.
3. Hold **Z** or press and hold the **Hold Z** button. Release to
   pause. **+1 pulse** advances one tick with the trigger down.
   Watch the remaining charge and the number of stones removed.
4. Press **P** to let the rock settle. **.** advances a single tick.
   Try a different aim or stop partway through a stone. **Retry**
   resets the shot and returns to the same pause.
5. Choose **79 pulses** and **80 pulses** to see the two reference
   runs. **L** jumps back to just before the first pressure failure.
   Press it again to see the moment before more than one tonne
   crosses the line, if that happens. Use **View tick** to scrub
   and **Latest** to return to the live simulation.

**H** toggles the stress map. Orange marks compression and blue marks
tension. The white box marks the most heavily stressed stone relative
to its limit. The laser reports strength after the pulse. The stress
map shows the preceding load calculation, labelled **Pre-cut** on
firing ticks. They can differ by one tick or refer to different stones.
Green arrows show support forces, with signed vertical values in kN.

**R** opens manual play. Use **A/D** for the tank motor, **←/→** to
pan, **↑/↓** for power and **Space** to fire. **J** changes weapons,
**Tab** switches seats and **E** toggles direct drive. Use **G** for
camera views and **B**, **N** and **M** to inspect impact waves.
**2P** retains the [shared keyboard](orbital-fracture.md#offline-controls).
The tunnel instrument has its own trigger and charge.

## What the film shows

The silent **orbital-quarry.mp4** compares independent runs side by
side. Each 20-second segment shows eight seconds of simulation. The
tank fires one 48 m/s round on tick 61 after a 90-tick warmup. The
cutting sequences start on tick 181. The simulations use seed 7 at 60 Hz.

| Film | Tank | Laser input | First pressure failure | Below at 8 s | Below at 30 s |
| --- | ---: | --- | ---: | ---: | ---: |
| 0:00 | 14.33° | Idle | 842 | 0 t | 0 t |
| | 14.33° | Pier, 20 pulses | 294 | 0 t | 0 t |
| 0:20 | 13.67° | Pier 20, then wall 80 | 284 | 3 t | 3.5 t |
| | 13.67° | Wall 80, then pier 20 | 302 | 6.5 t | 8 t |
| 0:40 | 5° | Wall, 79 pulses | 296 | 0 t | 0 t |
| | 5° | Wall, 80 pulses | 293 | 8.25 t | 10.75 t |

**Below** weighs moving blocks and full clods whose centres lie
inside the shaft below the dashed line. This line crosses the chamber
three metres below the central roof. Individual grains and rock still
part of the planet stay out of that reading. It measures the material
present at that instant. The 30-second runs received no further input.

### One stone out

The shot dislodges 27.75 tonnes. On the right the cutter takes out one
250 kg stone at tick 200. No more pulses follow. The neighbouring stone
crumbles 94 ticks later. Both tunnels stay clear beneath the line. The
uncut pier first takes damage at tick 490, just after the end of the
film, and loses its first stone at tick 842 (14.03 s). The cut brought
that failure forward by 9.13 seconds.

### Which cut first?

Each laser spends 65 kJ in 100 pulses and removes five stones. When the
wall goes first, the load has already weakened the pier by the time
the beam reaches it. The first pier stone gives way on the twelfth
pulse aimed there. The remaining pulses hit the newly exposed face.
Changing the order changes the damage and how the pile settles. The
run that breaks sooner admits less rubble in this example.

### One pulse more

On tick 259 both beams leave the last wall stone at 5% strength.
One extra pulse on tick 260 costs 10.625 kJ including the work of
breaking the stone into grains. On tick 261 the two roofs each carry
about 240 kN. The reactions reveal the difference.

| Vertical force | Stop at 79 | Continue to 80 |
| --- | ---: | ---: |
| Left wall | 64.5 kN | 0 |
| Pier | 181.3 kN | 286.5 kN |
| Right wall | −5.3 kN | −46.0 kN |

The pier acts as a fulcrum. The right wall pulls down on the
far end, so the pier carries more than the total downward load from
the pile. Both piers crack within three ticks of each other. With the
left wall cut, an 8.75-tonne section comes free on tick 316. The
one-tonne reading is crossed on tick 349. With the last stone left
in place, the walls keep the tunnel clear.

## How a pulse changes the structure

The instrument is mounted at (−6.45, 19.0) metres in the planet frame,
five centimetres off the corner of the recess. Aim covers 0° to 90°.
It shares ray filtering, charge expenditure, rock damage and grain
admission with the ship and tank cutters. The first solid hit takes
the pulse. Loose clods can intercept it. Fines pass through the beam.
The mount is a lab instrument with no collision body or motor model.

Each pulse costs 0.125 kJ and scores up to five durability points.
A breakthrough costs another 10.5 kJ and subdivides the stone into 16
grains. The maximum charge of 78 kJ can remove six full stones.
If the material cannot be admitted, the stone stays in place and
only the pulse is spent.

The order of operations matters.

1. Use the preceding physics contacts to solve the occupied rock
   frame and apply sustained wear. The 12-tick pressure window and
   the current force must agree on the overloaded face.
2. Cast the tunnel beam from its mount and apply one paid pulse
   before the next physics integration. Otherwise even a scratch
   could invalidate the pending contact sample on every firing tick.
3. Trace the rock connected to the crown. The sides and the base
   count as three possible supports. A severed foot at the bottom
   of the tunnel cannot support the roof above its gap.
4. While the load face is intact and the frame has two or more
   supports, keep overlapping ledges in the frame. Save their tips
   for another survey when rock opens elsewhere. A pressure failure,
   a breached load face or the loss of a second support lets the
   ordinary ledge survey take over. It decides which pieces can
   move on joints. Gravity, contact and joint failure then determine
   which pieces fall.

This retains [Keystone's limits](orbital-keystone.md#how-the-rock-carries-weight).
The static calculation follows added vertical pressure within one
bounded chamber. It stops after its first pressure failure. A laser
cut can change the load path before that point. Once a section moves,
the rigid-body simulation carries it. The stress map is a diagnostic
for the intact structure.

## Checks

- For the first tank shot, I tried 20 pulses from tick 181 at every
  third degree from 0° to 90°, plus 34°. Of 32 runs, 31 removed one
  stone and 13 went on to lose a stone to sustained load by tick 480.
  No run had over a tonne below the line at the end. Browser and
  native endpoints agreed on all 32, including charge, cut count,
  wear, failure timing and mass below.
- The six paired examples matched on every one of the 2,880 recorded
  native and WebAssembly samples. A separate dense frame calculation
  checked the changing wall connections on 981 live readings. The
  greatest errors were under 0.00003 kN in the support reactions and
  0.0006 kPa in cell stress.
- The six demos each accounted for 19,302 cell equivalents throughout.
  In the 30-second wall-first run the 384-grain pool filled and 94
  attempts to crush loose rock were refused. A single stone can
  account for multiple attempts. The blocked material stayed in the
  world. These are separate from cutter costs and frame wear.
- Eighteen earlier examples reproduced their previous output byte for
  byte. Tests also covered denied cuts, the last pulse on the wall,
  stress redistribution, delayed pressure failure, the desktop
  controls, touch input and two-player controls.

### Workstation timing

I cloned the state before the selected pulse on each side, alternated
which side ran first and timed the full step after four warmups.
Each median covers 40 repetitions. The first pair compares a normal
step with a cut. The second ends both cutting sequences. The last
compares stopping short with the final breakthrough.

| Scene | Tick | Left | Right |
| --- | ---: | ---: | ---: |
| One stone out | 200 | 8.52 ms | 9.88 ms |
| Which cut first? | 280 | 5.79 ms | 4.24 ms |
| One pulse more | 260 | 4.92 ms | 6.02 ms |

All 240 elapsed samples took under 16.67 ms. For the six WebAssembly
runs in Node without drawing, the median was 4.83 ms and the 95th
percentile was 8.92 ms. Four of 2,880 steps took over 16.67 ms.
The piles and collision work differ across scenes. These measurements
include that work. Pi timing remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_quarry
cargo test --locked --profile ci -p scenario-spacewars --lib -- quarry terrain::fracture::flexure
SPACEWARS_ORBITAL_SIEGE=quarry cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The desktop client puts the tunnel on the left and the surface on
the right. Use **Up/Down** to aim the tunnel laser and hold **Z** to
cut. The tank uses **Num 4/6** to drive, **PageDown** with **4/6**
to pan or **8/5** to vary power, and **Home** to fire. Press **R**
to reset. Use the offline player for the paired shots, stress map
and timeline.
