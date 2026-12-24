# The Cascade

What happens if the falling ledge hits another ledge? In this local
[Scorched terrain trial](scorched-terrain-trial.md), a second shelf
stands between the upper slab and P2. A strike can punch through the
deck. If the deck holds, the rubble can still snap its support.

## Try the same shot four ways

```sh
SPACEWARS_SCORCHED_TRIAL=cascade cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
cargo run --locked --profile ci -p scenario-scorched-earth --example cascade_trial
```

Let the tanks settle. Leave P1 at 14° and hold **Space** for half a
second. Release it and watch the upper pillar. After the slab drops,
watch the narrow support on the right. Gold marks tension, blue marks
compression and red marks overload. Tap **Tab + K** or click the
mode button to restart with the next rule.

| Native mode | Example number | What the fixed terrain feels in addition to its own load |
| --- | ---: | --- |
| Hit + load | 0 | Fresh impacts and the weight of rubble |
| Hit only | 1 | Fresh impacts |
| Load only | 2 | The weight of rubble |
| Neither | 3 | Neither additional effect |

In every mode a landing can chip the moving slab. The tanks, laser,
shells, gravity, wheel loads and [progressive cracking](quarry-stress.md)
work in all four. **T** resets the current mode. **Tab** changes tanks.
**A / D** drive. **J** switches between laser and shells. **Left / Right**
adjust elevation and **Up / Down** adjust shell speed. **V** advances
to [Flooded Quarry](flooded-quarry.md), where the slab lands in water.

For the offline player, **Impact** and **Weight** each compare one
effect against the control. **Both** compares both effects together
against weight alone. **F** pauses just before contact. Press **.** to
step one tick or **P** to resume. **B** changes sides and **G** takes
over the selected run. **R** resets to manual play with both effects on.

**Try to get clear.** Select Weight and 30 pulses. Press **F**, tap
**Tab** to take over P2 and hold **A** for two seconds. Compare that
with waiting until the lower shelf has fallen. In a fixed replay,
driving left from tick 320 took P2 to x = 1.62 m. Starting at tick 510
left it at x = 6.30 m. Both tanks still had 100 HP.

## What fell

The example uses seed 7 and two parked tanks. It waits 90 ticks, then
counts from 1 for 14 seconds at 60 Hz. Each row repeats the same cut
in the four modes. All three controls kept the lower shelf intact.

| Laser pulses | Upper release | First shelf hit | Closing speed | First lower release with impact | First bending damage with weight alone | Lower release with weight alone |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 28 | 333 | 388 | 17.43 m/s | 11.25 t on tick 388 | 411 | 34.25 t on tick 522 |
| 30 | 293 | 352 | 18.68 m/s | 11.25 t on tick 352 | 374 | 34.25 t on tick 485 |
| 60 | 231 | 287 | 17.91 m/s | 12.00 t on tick 287 | 308 | 34.25 t on tick 421 |

**Follow the 30-pulse cut.** The laser stopped on tick 30. Four cells
failed in succession and the last one freed 55 tonnes. The slab turned
against the stump and hit the shelf with its right corner.

- **Impact enabled.** The first blow cracked 14 cells, released 30 as
  clods or fines and detached a further 11.25 tonnes as solid rock.
  Later hits brought that last figure to 11.50 tonnes. With the deck
  broken, little of the slab's weight reached the pillar. The same
  cut gave the same result with weight enabled or disabled.
- **Weight alone.** One end rested on the stump and the other loaded
  the shelf through loose rock. The narrow support shed two cells.
  It was carrying 29.02 tonnes of rubble when it let go, 2.22 seconds
  after the hit. The whole deck came down.
- **Control.** The slab chipped and settled. The deck stayed up.

The lower tank finished all twelve runs with 100 HP. Rock jammed
around it in several runs. A falling shelf does not guarantee a crush
or a clear route out. A slightly different trigger time can change the
contact. The example gives exact pulse counts for comparison.

The material audit kept all 8,766 cell equivalents, or 2,191.5 tonnes,
across the field, detached bodies, clods, fines and deposits. Lower fall
counts solid pieces detached by impacts and support failure in the pit
above the floor. It excludes loose cells. A piece may break up later.
The rubble reading is the load reaching fixed rock there, including the
remaining foot of a broken pillar.

## How one fall starts another

**At contact.** The existing solver charges the two surfaces separately.
The trial takes the strongest eligible new fragment landing in a tick
and locates both faces of that same collision. In the 30-pulse case
the slab received 330 kJ and the shelf received 2,239 kJ. When enabled,
the shelf uses its own share for a local rock pulse. Of that first
share, about 179 kJ went into fracture and 461 kJ into ejection. The
rest dissipated. The solver already handled the collision impulse.
Resting contact supplies no new work. A changed terrain revision
invalidates the old hit. A refused edit leaves the rock in place.

**After landing.** For the load estimate, a fragment, clod or grain
must be moving at most 0.8 m/s and turning at most 0.35 rad/s. A
supporting contact needs an upward normal component above 0.45 and
separation at most 15 mm. Following those contacts from the ground
gives an order in which to pass weight back down. An airborne pile
has no route to the ground. A slab can have a short route to the
stump and a longer route through several grains to the deck.

Each piece combines its own mass and first moment with the loads
above it. The two outer contacts split that weight according to the
combined centre of mass. A tipping piece loads only the nearer edge.
A jam can contain cycles. The trial resolves a grounded piece with
the fewest outstanding contacts first and ignores links back up the
resulting order. This keeps a tonne from travelling around a loop
and counting twice.

**At the support.** Each connected section carries only loads that
actually reach it. The same bending and compression calculation as
in Breaking Point extends down to the pit floor on the right. The
first overloaded strip can weaken, shed grains and eventually detach
a second body. There is no scheduled collapse.

## Limits

This is a two-dimensional estimate for upright rock. It uses the two
widest contacts, ignores side friction in the load estimate and does
not route the weight of a tank through a pile. Ordinary collisions
still act on the tank. Only one dominant crack grows and one eligible
landing reaches the fracture calculation per tick. Simultaneous hits
and tightly jammed piles are approximations. The lower-shelf counters
use the pit location, so later deposits there can contribute too.

The experiment is confined to Cascade. Ordinary duels, Clock and
Spacewars do not enable it. Raspberry Pi timing remains open.

## Workstation checks

The browser ran nine pairs covering all twelve cases. All 450 recorded
values agreed with the native example within 0.0001. The 18 earlier
Breaking Point runs matched their previous output exactly.

In headless Chrome, one idle Cascade simulation averaged 0.16 ms per
tick. With 30 pulses and both effects, the mean was 1.95 ms and the
95th percentile was 4.30 ms. With both effects off the same cut averaged
0.57 ms. Each figure covers three 840-tick runs after warmup. These
measure the simulation alone. Drawing and the second side of a comparison
add work.
