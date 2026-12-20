# Orbital Rockfall

A tank can drive nine metres with a block still wrapped around its gun.
It can also survive a 417.75-tonne roof with neither wheel free. This
local follow-up to [Orbital Pressure](orbital-pressure.md) separates
three things a driver needs to know after a collapse. Can I shoot? Can
I move? Will the frame hold?

## Try the escape

Open the workstation copy of `orbital-rockfall.html` offline. Choose
**Break out** and run **19 pulses**, then **20 pulses**. Set speed to
¼× or use **P** to pause and **.** to step. The cutaway on larger
screens shows the rock at the gun pivot with the tank artwork hidden.
At tick 66 the nearest clod has 5% strength left. Step once more in
the second run to see it break into sixteen grains.

To take over, start the demo and press a tank control. **R** starts
a fresh manual attempt. Hold **Space** to cut the corner for 20 ticks,
release while the roof falls and fire again to dig. Drive forward with
**D**, reverse with **A** and release to brake. The arrows pan and
adjust power. **J** switches weapons, **Tab** swaps seats and **F**
replays the selected opening. **2P** shares the keyboard using the
[two-player controls](orbital-fracture.md#offline-controls).

The cross marks the first rock on the line from pivot to muzzle. Blue
rings show wheels exerting an impulse against loose clods or detached
blocks. Road contact and fine dust do not light them. A ring can flash
as a wheel rolls over a stone. It takes the travel reading and the
response to throttle to tell whether the tank is stuck. The gauges
sample the completed physics step just before the cutters fire. The
cutaway shows the material after that pulse.

## Three pairs at 60 Hz

The tank points 5° above the left horizon. The first 20 pulses sever
one supporting cell. Within each pair the second driver holds the
cutter for one extra tick in the rubble. Both runs use the same tank,
rock, aim and drive inputs. Distances are signed positions along the
road in the planet's rotating frame after seven seconds.

| Site | Falling material | Second burst | Forward drive | Short burst | Extra pulse |
| --- | --- | --- | --- | --- | --- |
| Scree | 13.25 t in 11 blocks | 39 or 40 ticks from tick 62 | 106–345 | 9.59 m, gun buried | 9.58 m, gun clear |
| Slide | 57.25 t in 20 blocks | 19 or 20 ticks from tick 48 | 95–344 | 4.61 m, both wheels in rubble | 10.50 m, both wheels clear |
| Caprock | 417.75 t in 24 pieces | 59 or 60 ticks from tick 45 | Parked | Crushed on tick 122 | Pinned with 15.7% of the frame left |

**Free the gun** shows what the second hole buys. On the first run
a moving block obstructs the gun for 382 ticks, all the way to the end.
On the second the gun spends 252 ticks in rock. The two tanks travel
within a centimetre of one another.

**Break out** turns on one loose clod. Scoring it for 19 ticks leaves
the pile in the same place as holding fire. Completing the cut on tick
67 lets the blocks shift before the driver moves. The tank's existing
route check reports an obstruction on 146 ticks in the first run and
one in the second. The wheels press on rubble for 246 ticks in the
first run and none in the second. Small clods can still ride along on
the tank.

**Hold the roof** keeps both brakes on. The amber trace shows roof
force and the mint trace shows the frame remaining. The dashed line
marks 4.8 MN on the compressed force scale. The pressure model counts
work transmitted through the chassis between loaded faces. The frame
can fail with all 100 points of armor left.

Choose **Pulses** and **Try it** to vary just the second burst. In this
fixture a complete cut costs 20 pulses. A partial cut still costs charge.

| Pulses from tick 45 | Extra cells removed | Result at seven seconds |
| ---: | ---: | --- |
| 0–19 | 0 | Crushed on tick 122 |
| 20–39 | 1 | Crushed on tick 117 |
| 40–59 | 2 | Crushed on tick 122 |
| 60–79 | 3 | Survives with 15.7% of the frame |
| 80–100 | 4 or 5 | Survives with 19.4% of the frame |

Removing the first cell changes how the pile bears down and brings
failure forward by five ticks. The third opening relieves enough load
to survive the recorded interval. This is a sensitive comparison at
a fixed aim and start time. A moving face can take the beam off a
partially cut cell. Pulse counts alone cannot predict another pile.

## Can you dig out later?

The late attempts start from the stalled Slide tank at tick 420.
Holding the same aim for another 80 pulses clears four more cells.
After driving and braking, the tank ends just six centimetres farther
along. In separate runs the driver pans right for one to five seconds
before digging.
Several angles clear the gun. After five seconds of forward input and
a pause to settle, all 14 attempts with different aim, cutting or
reverse inputs finish between 4.68 m and 4.73 m.

Under Caprock the survivor still has 15.7% of its frame at 30 seconds.
In two more runs the driver requests forward or reverse for 250 ticks
starting on tick 501. The route check refuses every one of those
inputs. Both tanks finish at the same 0.15 m position as the parked
tank. The current controller brakes when it cannot find a safe route.
That limits what we can infer about the traction available under
rubble. The next experiment, [Orbital Traction](orbital-traction.md),
replays these piles and lets the driver put power through the wheels
when the route check calls for a stop.

## What moves

The roofs have preset dry joints in staggered rows. Removing the last
support lets disconnected rock separate along those joints. In Caprock
only the bottom two metres have joints. The rest falls as one piece.
The split preserves source cell positions and each piece inherits
the parent's motion. The landing can chip off more clods. Gravity,
contacts, wheel forces and the existing frame model determine the rest.

Either cutter can work a loose clod. Damage follows the cell as it
moves. A complete cut needs room for all sixteen fine grains. They
inherit the clod's motion and the cutter supplies the ejection energy.
If capacity runs out the clod stays in the pile. An incomplete cut on
a solid keeps a landing already measured on the same surface when the
collision shape is unchanged. An older hit or a changed shape still
fails the revision check.

The gun reading is a sight line through the drawn barrel. The turret
has no separate collision body. The roof joints are prescribed and
open only after detachment. This leaves progressive cracking under
load, continuous soil compaction and a driver's view through opaque
dirt for future experiments. Live matches keep their existing rules.

## Reproduce it

Run the paired openings or drive either seat in the native client.
The other sites are `scree` and `caprock`. **Home** fires, **Num 4/6**
drive, **T** swaps the tank weapon and **R** restarts.

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_rockfall
SPACEWARS_ORBITAL_SIEGE=slide cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The six runs agreed across 132 native and browser checkpoints at the
printed precision. The six earlier orbital demonstrations reproduced
their saved output byte for byte. Material totals include attached and
detached solids, loose cells and groups of sixteen fine grains.

The native and browser runs agreed at all 101 burst lengths on first
contact, loaded ticks, first yield, loss and final frame integrity.
Sixty tanks were crushed and 41 survived with damage. Three 30-second
mixed-control runs kept the starting material count at every one-second
check.

On the busy workstation, a warmed Node run of the WebAssembly build
took 2.19 ms per step at the median and 8.97 ms at the 95th percentile.
One of 2,520 steps exceeded 16.67 ms. The slowest step took 21.56 ms.
These measurements exclude drawing, diagnostics and startup.
Pi timing is deferred.
