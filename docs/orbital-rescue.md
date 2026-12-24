# Orbital Rescue

Put a tank under the [split roof](orbital-divide.md). Can the driver
reverse out before the shaft fills up? What happens if the driver
fires with the gun blocked? A second site tests the tank under a
single falling mass.

This is a local Terrain Lab experiment. It leaves ordinary matches
alone. The controls give each tank a command each tick. Contacts,
the motor, weapon fire and the [tank frame](orbital-pressure.md)
determine the outcome. The refuge is a mark on the moving planet.
Crossing it grants no protection.

## Try three consecutive starts

Open **orbital-rescue.html** offline. Choose **Two ticks** and
**Move at T29**. Watch the triangle under the chassis. The first
time its centre reaches the green line at local x = −10 m, the
player records the tick. The marker is 3.75 m inside the tunnel.

Use **+** and **Try tick** to start at 30. Repeat for 31. The laser
fires straight up for 20 ticks starting at 61. On tick 80 it cuts
the half-metre link and releases an 881.75 tonne slab. The driver
requests 240 ticks in reverse, then brakes.

| First reverse tick | Peak roof force | Armor left | Outcome at 14 s |
| ---: | ---: | ---: | --- |
| 29 | 146.64 MN | 94.02 | Crossed at tick 224 with the frame intact |
| 30 | 108.04 MN | 95.77 | Stayed 2.17 m short with the frame intact |
| 31 | 131.21 MN | 95.97 | Crushed at tick 128 |

The biggest hit lands on the first tank. The edge slips off and
the driver can keep going. On the third tank, the roof and the
running gear keep squeezing the frame. The peak steady force
through it reaches 15.24 MN, above the 4.8 MN yield threshold.

Select **Yield** in the third run and step with **.**. The frame
has 36% left at tick 117 and less than 2% at 119. By 128 all
1,280 kJ of frame capacity are gone. All that work came from
steady loading. The armor gauge freezes on the last surviving
reading. The red cross marks that tank's last position.

A tick is 1/60 s. Moving two ticks earlier is no guarantee of
escape. Of eleven starts from 24 through 34, three reached the
line (24, 25 and 29), five survived short (26–28, 30 and 32)
and three were crushed (31, 33 and 34). These are fixed inputs
in one geometry on seed 7. Small changes in contact and orientation
at the edge matter.

## A tank under the quarry

The first two encounters share a service tunnel and a surface gun.
The surface tank starts at 5°, pans for 23 ticks and fires at
tick 61 at 48 m/s. The driver controls the tank below it throughout.
Falling material opens a gap at 144, before the first laser pulse.
The tunnel cutter fires at 50° from ticks 181 through 240, cutting
two stones. Stones under pressure fail at 224 and 298.

### Beat the fall

Give both drivers four seconds in reverse. Start at tick 330 and
the tank crosses at 471. Wait until 580 and the wheels roll 5.57 m
during the powered interval while the chassis gains just 0.67 m.
After 14 seconds it sits under rubble 4.66 m short. Neither tank
has lost armor or frame strength. Wheel travel is mean absolute
rim travel and includes slip and time off the ground. The player
accumulates it from the start of the encounter.

### One round

Start both tanks at tick 380. Hold reverse through 669. In one
run tap the trigger on tick 421. Both positions, controls and
readings agree through tick 420, when 1.18 m of barrel extends
beyond the first obstruction. Select **Blast**, then step once.

The shot record says the muzzle was blocked. In one step the
shell burst on ground and cost its own tank 20.31 armor. The
orange ring marks the recorded blast position. The count of
terrain cannon hits did not increase. This result shows a
successful escape after a close blast. It does not establish
that the shot bored through the rubble.

The firing tank reached the line at 526 and settled at x = −10.98 m.
The other stopped at x = −8.64 m. The same throttle and firing
rules apply on both sides.

## Drive

- The offline player runs the Rust simulation locally. The film
  **orbital-rescue.mp4** shows the three pairs. **orbital-rescue-ticks.mp4**
  adds the middle start to the last comparison.
- **Reverse at** sets the departure tick. **Try tick** reruns the
  selected input sequence. In the firing version of **One round**
  the trigger follows departure by 41 ticks.
- **Take wheel** pauses just before departure. Hold **A** to reverse
  or **D** for forward. Release to brake. Use **Left/Right** for the
  barrel, **Up/Down** for power, **Space** to fire and **J** to change
  weapons. The tunnel cutter follows its program until you adjust it.
- **P** pauses. Markers jump to the tick before the event. Step with
  **.** or use the slider. **Latest** returns to the live state. Review
  is read-only. **F** restarts the drive. **R** resets for manual play.
- In the native client, **rescue** gives the surface shot and the lower
  tank. **rescue-press** starts under the heavy slab. Drive with
  **Num 4/6**, fire with **Home**, aim the separate tunnel laser
  with **Up/Down** and hold **Z** to cut. The user supplies the laser
  timing in both native sites.

## Checks and limits

The three pairs run for 840 ticks each. Native Rust and WebAssembly
agreed across 5,040 samples. The largest difference in local position
was under 0.000002 m and in tilt under 0.000002°. The other recorded
fields matched at single precision. These comparisons cover only the
six replays. The material audit retained 19,223 cell
equivalents in the quarry and 19,136 under the slab. Whole clods,
solid cells and fines all count. Twenty-one earlier examples matched
their previous output byte for byte.

No terrain release or pressure break of attached rock was refused.
The separate pool of 384 fine grains filled in three quarry runs.
The early escape in **Beat the fall** recorded 34 attempts to crush
loose stones without room for the grains. The reverse-only drive in
**One round** recorded ten. A stone can retry on later ticks. It
keeps its material and remaining strength in the meantime. The
firing run filled the pool but recorded no such refusals.

The tank uses the lab's direct drive and the loaded-contact support
test described in [Orbital Pressure](orbital-pressure.md). The
monolith is a separate test of sustained squeezing. The quarry roof
did not produce a fatal crush in these four drives. The structural
calculation remains local to the chamber.

### Workstation timing

Each native comparison cloned both worlds immediately before
the indicated step. Four warmups preceded 40 timed steps per side
in alternating order. The table gives median elapsed time in the
repeat with less competition for CPU, excluding drawing and cloning.

| Tick | First input | Second input |
| ---: | --- | --- |
| 580 | Late drive 7.22 ms | Early drive 7.98 ms |
| 421 | Reverse 6.82 ms | Fire 7.03 ms |
| 117 | Start 31 at 5.61 ms | Start 29 at 3.31 ms |

All 240 native samples in the repeat stayed within 16.67 ms.
For 5,040 WebAssembly steps in Node without drawing, the median
was 6.63 ms and the 95th percentile was 10.05 ms. Seven steps
exceeded 16.67 ms, the longest taking 20.16 ms.

During competing builds and tests, 65 of 240 native steps and
1,842 of 5,040 WebAssembly steps exceeded the budget. The latter
had a median elapsed time of 13.32 ms and a 95th percentile of
36.02 ms. The offline player can slow down under load. Pi timing
remains deferred.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_rescue
cargo test --locked --profile ci -p scenario-spacewars --lib -- siege::rescue quarry terrain::fracture::flexure
SPACEWARS_ORBITAL_SIEGE=rescue cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
SPACEWARS_ORBITAL_SIEGE=rescue-press cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

Keep the player, recordings, recovery patch and run logs on the
workstation. The checks archive includes the column order, build
commands and scripts.
