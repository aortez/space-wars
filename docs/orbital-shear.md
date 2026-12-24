# Orbital Shear

How long can the last sliver of rock hold a roof after the laser
goes dark? In [Orbital Excavation](orbital-excavation.md) the tank
can leave the link at 5% strength. This Terrain Lab experiment puts
the roof on a bending joint before the first shot. Gravity can now
finish the cut, and the first falling stones can warn the driver.

## One more pulse

Both roofs have the same footprint at the tunnel mouth. Trimming
the top reduces the mass from 881.75 to 218 tonnes. On seed 7 the
tank pans to 42.33°, starts firing at tick 77 and holds its brakes.
Each pulse takes 0.125 kJ and five points of strength. The beam
never penetrates the link in these six trials.

| Roof | Pulses | Strength when firing ends | First chip | Release | Tank after eight seconds |
| --- | ---: | ---: | ---: | ---: | --- |
| 881.75 t | 0 | 100% | — | — | Intact |
| 218 t | 16 | 20% | — | — | Intact |
| 881.75 t | 16 | 20% | 107 | 234 | Crushed at 279 |
| 218 t | 18 | 10% | — | — | Intact |
| 218 t | 19 | 5% | 163 | 348 | Survived |
| 881.75 t | 19 | 5% | 103 | 121 | Crushed at 150 |

The event columns give ticks at 60 Hz. With 16 pulses, both links
could still carry 4.80 MN. The next tick measured 2.23 MN on the
short slab and 12.64 MN on the tall one. On the tall slab the first
point of load damage came off at tick 98. The corner dropped 16
grains at tick 107. The far end sagged 46.9 cm by release, when
the link broke into another 16 grains. The tank still had all 100
armor points when its frame failed.

Under the short slab, 18 pulses left just enough capacity at
2.40 MN. The nineteenth cut it to 1.20 MN. With the trigger
released, that slab took 4.22 s to break free and sagged 35.2 cm.
The tall one took only 0.43 s and sagged 8.4 cm. In a separate
control a twentieth pulse severed the short slab's link directly
at tick 96. That cut spent only weapon energy.

## Time to get clear

In **Escape** the heavy slab gets the same 16 pulses each time.
The driver reverses for 210 ticks, then brakes. The refuge line is
at x = −10 m in the rotating planet frame.

| First reverse tick | Roof release | Result |
| ---: | ---: | --- |
| 107 | 240 | Crossed at 248 |
| 165 | 235 | Crossed at 306 |
| 187 | 234 | Crushed at 273 |

Waiting another 22 ticks (0.37 s) from 165 cost the driver the
tank. Vehicle motion, contacts and solver steps can change the
release tick. These are three runs from one starting position.

## What carries the load

The cap starts as a separate rigid terrain body. It has its own
mass, collision shape and velocity during the 90 settling ticks.
A [flexure](orbital-flexure.md) holds it to the bank. The detached
mass counter starts counting it when the joint breaks. The gauge
measures the drop of the lower right cell centre from its original
20 m level in the planet frame. It keeps the last reading at release.

- The lab uses a 0.5 m high rock face, 0.4 m thick, with a 5 mm
  compliant seam. Its assumed shear strength of 120 MPa gives
  24 MN of capacity. Both capacity and bending stiffness scale
  with the weakest remaining face. Refilling a hole cannot repair
  the original joint.
- The transverse impulse from the last solver iteration times the
  iteration count divided by the tick duration estimates the load.
  A 120 ms filter smooths the result. Substeps can change the
  estimate. Excess load divided by 24 MN sets the fraction of a
  maximum wear rate of 20 points per second. Damage accumulates
  in fractions and takes effect in whole points.
- As the joint softens under load, the loss of elastic energy is
  half the stiffness reduction times the squared bend angle in
  radians. This pays for separation at 1.5 kJ per full cell,
  prorated by damage, and 9 kJ to subdivide one cell into 16
  physical grains. The laser keeps a separate energy account.
  Grains inherit the parent motion. A refused grain release leaves
  the last strength point in place.
- One exposed bank corner can chip off when the joint has released
  enough unspent energy. Its position and the joint are specified
  by this test map. The timing follows the load. Finding weak
  sections in arbitrary terrain and sharing the weight between
  several live supports remain open problems.

## Try it

In the offline player choose **Notch** and **19 pulses**. Pause
after the burst, move **View tick** to 94 and choose **Drive from
T94**. Wait for the tank controls. Press **P** to let the roof
settle with 10% left. Repeat and press **Fire ×1** once before
**P**. Watch for **Chip** and **Drop** in the replay.

**Take wheel** in **Load** and **Notch** pauses at tick 76.
In **Escape** it pauses just before the selected reverse tick.
Hold **A/D** to reverse or advance and release to brake. Pan with
**Left/Right**, adjust power with **Down/Up**, swap weapons with
**J** and fire with **Space**. **P** pauses, **.** steps, **L**
cycles through events, **G** changes view and **H** toggles the
gauge. **F** replays and **R** resets for manual play.

Use **shear** or **shear-short** in the native client. Drive with
**Num 4/6**, hold **Page Down** with those keys to pan, switch
weapon with **T** and fire with **Home**. The separate tunnel
cutter uses **Up/Down** and **Z**.

## Checks and cost

The nine 480-tick runs conserved 16,480 cell equivalents on the
short map and 19,135 on the tall one. No release was refused.
The second native trace matched byte for byte. Across all 4,320
samples, the only differences in WebAssembly were tank positions
within 0.000002 m. Keyboard takeover reproduced all nine outcomes.
All 23 earlier examples matched their prior outputs byte for byte.

The workstation probe cloned the state before each step, alternated
the pair and kept 40 samples per side after four warmups. Median
elapsed times in the repeat exclude cloning and rendering.

| Step | First input | Second input |
| --- | --- | --- |
| Load, tick 234 | Short 0.13 ms | Tall 5.76 ms |
| Notch, tick 348 | 18 pulses 0.13 ms | 19 pulses 0.85 ms |
| Escape, tick 273 | Start 165 at 5.73 ms | Start 187 at 5.56 ms |

WebAssembly simulation in Node took a median 4.10 ms per tick,
7.22 ms at the 95th percentile and 13.07 ms at most. These timings
exclude drawing and browser controls. Pi timing remains deferred.
The experiment uses the lab's direct drive and loaded contacts.
Ordinary matches and bots are unchanged.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_shear
cargo test --locked --profile ci -p scenario-spacewars --lib -- siege::shear
SPACEWARS_ORBITAL_SIEGE=shear cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The player, films, patch, build instructions and raw measurements
stay on the workstation.
