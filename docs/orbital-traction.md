# Orbital Traction

The driver asks for five seconds of forward throttle. With the route
brake on, the tank gets 10 cm farther. With direct drive, it rolls
11.24 m and shakes a block off its gun. The same motors can also
climb the tank onto its roof.

This local experiment resumes two [Orbital Rockfall](orbital-rockfall.md)
runs. It replays the original inputs to make the piles, including
every cut, landing and loaded wheel. The recovery clock and the ruler
start when control passes to the driver. The tank keeps its position,
velocity, frame damage and remaining cutter charge.

## Drive it

Open the workstation copy of `orbital-traction.html` offline or watch
`orbital-traction.mp4`. Select **Push through** and try **Route brake**
and **Direct drive**. Press **P** to pause, **.** to advance a tick
and **F** to replay. The blue rings mark wheels carrying an impulse
against rubble. The cross marks rock in the line of the barrel.

For manual control, select **Direct drive**, press **R** and hold
**D**. **A** reverses. Release to brake. **E** toggles the route
brake while keeping the current pile. Try backing up for about a
second and a half before changing direction. Use ¼ speed to watch a
wheel lift. You can still pan and adjust power with the arrows, swap
weapons with **J**, fire with **Space** and switch seats with **Tab**.
**2P** shares the keyboard using the
[two-player controls](orbital-fracture.md#offline-controls).

## Three recoveries

Each demonstration applies a drive command for 300 ticks and brakes
for another 60. A tick takes 1/60 s. Travel is signed displacement
along the rotating road, measured from the recovery start. These
readings use seed 7.

| Run | Driver input | Motor active | Travel | What happened |
| --- | --- | ---: | ---: | --- |
| Push through | Guarded forward | 24 ticks | +0.10 m | Gun buried |
| Push through | Direct forward | 300 ticks | +11.24 m | Clear of the pile |
| Rock it loose | Reverse 1.50 s, then forward | 300 ticks | +5.43 m | Back on level ground |
| Rock it loose | Reverse 2.50 s, then forward | 300 ticks | +0.74 m | Upside down |
| Under pressure | 60% forward | 300 ticks | +0.03 m | Frame holds at 15.7% |
| Under pressure | 60% reverse | 280 completed readings | −0.19 m | Crushed on tick 281 |

### Push through

The slide has already stalled the tank at 4.61 m on the original
road, seven seconds after the first shot. Both wheels touch rubble.
The route check calls for a stop on the first tick in both copies.
The guarded driver loses 276 of the 300 requested ticks to the brake.
Direct drive keeps the motors engaged. Once the tank has moved, the
route check sees a different path and flags only 53 ticks in total.

The original loose clods keep their individual identities. For clods
loaded by the wheels in the direct run, the largest separation between
the same clod in the two copies reaches 33 cm within one second.
That measures the difference between two paths, including the
subsequent motion of the pile. The driver fires no further shots.

### Rock it loose

The same slide now tests two ways to reverse out. Both drivers have
direct drive. The first changes direction at tick 91. The second
keeps going until tick 150, passes vertical on tick 138 and lands
upside down. At tick 180 both wheels on that tank are turning at
about 2.5 m/s at the rim with no loaded contact. Total rim travel
is similar in both runs, 11.48 m and 11.67 m.

Set **Reverse** and press **Try it** to change how much of the five
seconds is spent backing up. In a sweep from 0 through 180 ticks,
45 attempts passed vertical and 43 finished past it. Try 136, 137
and 138 ticks. The first and third tip back to the original side
of vertical. Both are still steeply tilted at the end. These timings
describe this pile and this starting pose.

### Under pressure

The parked tank survived a 417.75-tonne drop by cutting a third hole
on Rockfall tick 104. This run picks up on tick 150, with 15.7% of
the frame and 100 points of armor. Both drivers use direct drive.
The forward tank moves only a few centimetres. Reversing shifts
the tank into a tighter squeeze. The frame fails with all 100 armor
points still on the tank. The amber trace shows force on the roof,
the green trace shows the frame remaining and the dashed line marks
the 4.8 MN yield force. Travel freezes at the last surviving sample.
See [how the load counts](orbital-pressure.md#how-a-squeeze-counts).

## What the instruments measure

* **Rim** uses wheel rotation relative to the hull and the stock
  0.65 m tire radius. The bars show signed speed. The distance
  counter integrates absolute rim speed averaged over both wheels.
* **Slip** compares the velocities of the tire and the other body
  at the same point, along the tangent of the strongest contact
  carrying impulse on each wheel. A moving clod contributes its own
  motion. **FREE** means there is no loaded contact to sample. An
  unloaded wheel contributes zero to the two-wheel distance average.
  The reading estimates sliding at the end of each step.
* **Tilt** follows the chassis relative to the road. Passing vertical
  starts a record of the first tip. The reading continues to change.

The route check still runs in direct drive. Only the designated crewed
tank can pass its drive intent to the stock motors over a refusal.
The driver can also drive off an edge or spin the wheels in the air.
Normal matches, guards, unfinished tanks and the earlier experiments
keep their existing controls. This trial uses existing movable rock
and clods. For tires that can dig their own ruts and firm up the road under
load, see [Orbital Soil](orbital-soil.md).

## Reproduce it

The native two-seat view starts in direct drive. Use **Num 4/6** to
drive, **E** for the route brake and **R** to reset. Select
`traction-cap` for the heavy roof. The paired examples supply inputs
on the same simulation steps as the offline player.

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_traction
SPACEWARS_ORBITAL_SIEGE=traction cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

In an early comparison, rounding the planet's orbit differently by
0.061 mm on recovery tick 206 changed a later brake decision. The
recovery uses the terrain engine's wider trigonometric calculation
for the orbit direction and local readings. The native and browser
runs agreed on all 144 sampled states within measurement precision
and on the measured outcomes of all 181 reverse timings. The seven
earlier orbital examples reproduced their prior output byte for byte.

A warmed workstation run of the browser physics in Node took 1.96 ms
per step at the median and 7.29 ms at the 95th percentile. The
slowest of 2,160 steps took 9.65 ms. This excludes setup, replaying
the original collapse, drawing and diagnostics. Pi timing is deferred.
