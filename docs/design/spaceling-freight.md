# A plank for the rain

The Clock pilot can use its [rocket sled](spaceling-workshop.md) to
stage a step for a covered ledge. The sled has one short, straight
run. It needs to stop with a loose plank where the pilot can pick it
up and fly past the lip. The step kept the pilot drier in 30 paired
showers. On [open ground](#could-the-pilot-skip-the-sled) the pilot
could also carry the plank straight from the stand. A [low opening
in a test rig](#when-does-the-sled-help) gave the sled a job the
pilot usually couldn't do by hand.

## Watch one delivery

Set Clock to 4∶3, seed 3268, 24-hour time starting at 12:28:06.
Disable automatic events and advance one second per 60 physics ticks.

1. Preview Tanks and let it finish. Wait 150 ticks (2.5 seconds).
2. Preview light rain. After it drains, preview Evergreen. Let it grow
   for 600 ticks, then preview Falling.
3. Keep the clock running. Watch the pilot pull the peg and saw through
   the block. The minute digit loses its ledge at 12:31 and offers
   another at 12:32.
4. Once the pilot has landed on the plank, wait a second and preview
   another light shower.

With the tank physics at [a67bfa12](https://github.com/aortez/space-wars/commit/a67bfa1203b489c25615e7ee6647a1bcf980281f),
the pilot puts a 30 kg plank about 19 mm past the intended
pickup mark. It waits out the missing ledge, returns to the bank and carries
the same plank about 28.5 m up. One jump puts its boots 49 cm above
the ledge. Runoff wets the bare ledge for nearly 13 seconds and never
reaches those boots.

The [running test](../../scenarios/clock/src/stranded/tests/wood/step/workshop/freight.rs)
also has a 220-tick opening for the alternate tank landing in
[#1089](https://github.com/aortez/space-wars/pull/1089/commits/d39309275f9bf5853c9c82b3e3bb6d5b62ab889b).
The inputs set the time and events. The pilot chooses the block, the
destination and the burn.

## Work backward from the ledge

1. **Choose a pickup.** After testing the motor, fitting it low and
   pulling the peg, the [pilot](../../scenarios/clock/src/stranded/workshop/freight.rs)
   looks ahead for a covered cell. The loaded flight needs room to
   rise beside the lip, swing the plank over it and land with a fuel
   reserve. The pilot needs a clear, dry takeoff with no crow nearby.
   It aims the center of the plank 65 cm behind the takeoff point,
   leaving 40 cm from the suit centerline to the near end. A
   target 0.50–1.00 m ahead is a candidate. Without one the pilot
   keeps the original block intact for the ordinary sled run.
2. **Make the load.** The [saw](../../crates/engine-rapier/src/spaceling/joinery/freight.rs)
   must stay in reach above the casing for one second. The 75 kg
   block becomes a 50 × 20 cm plank and a 45 kg deck measuring 50 × 30 cm.
   The plank keeps the original body ID. The deck uses the tree's
   spare cut, which could otherwise make a cleat. Both pieces inherit
   the original velocity field. The clamp stays in place on the lower
   piece, holding the 37.5 kg engine. Friction carries the loose plank.
3. **Stop at the mark.** At 60 Hz the [sled](../../crates/engine-rapier/src/spaceling/joinery/sled.rs)
   compares the predicted stop on closing the valve now with the stop
   after one more tick of thrust. It uses actual plank speed relative
   to the bank, local gravity, surface friction and mass-weighted
   damping. The deck also has to clear its starting footprint. There
   is no powered brake or correction after cutoff.
4. **Come back for the plank.** Delivery requires 15 consecutive ticks
   within 70 mm of the mark, at most 0.05 m/s and 0.25 rad/s, level
   and supported on the deck. The [navigation goal](../../crates/engine-rapier/src/navigation.rs)
   expires after two seconds. The pilot can leave the parked sled.
   On return it checks the plank, walks into reach and uses the
   [usual grip, ascent and step](../../scenarios/clock/src/stranded/scavenging/step.rs).
   The engine stays behind. The pilot remembers the step as shelter.

### When the digit changes

A pilot that saw the minute turn avoids committing to a pickup on
that digit during the last 15 seconds of the minute. It estimates
elapsed time from the simulation, so a paused or accelerated display
can surprise it. A new surface must offer cover at the same cell
and allow the original takeoff. The target never moves with the load.

With a 680-tick pause before the first rain, the roof disappears
while the pilot backs away from the nozzle. The pilot leaves the
plank on the unlit sled. When cover returns it checks the start,
runway and exhaust again. This time the motor fires for 25 ticks
and keeps 83 ms of charge. A displaced load, a blocked path at
ignition or a broken mounting can still end the attempt.

In `spacewars-cli clock state --json`, follow
`stranded.spaceling.workshop.delivery`. It names the cell, plank,
target and takeoff coordinates. Positive `error_mm` means past
the mark along the launch direction. `travel_mm` tracks the deck.
`awaiting-ledge` is a hold before launch and `awaiting-pickup` is a
hold after parking. The handoff to the normal wood trip happens
at `parked`. Check the actual support under the boots for success.

## What the motor buys

We replayed ten selected deliveries with three valve settings each.
Every set started with the same target, charge and body motions for
the suit, motor, deck and plank. We recorded the plank 90 physics
ticks after ignition. A negative error means it stopped short.

| Start | Wait in ticks | Direction | Mark from start | Ticks fired | Pilot error | Full burn error |
| --- | ---: | :---: | ---: | ---: | ---: | ---: |
| 12:28:06 | 110 | Left | 837 mm | 24 | −24 mm | +378 mm |
| 12:28:06 | 150 | Left | 733 mm | 23 | +19 mm | +482 mm |
| 12:28:09 | 150 | Left | 759 mm | 23 | −7 mm | +457 mm |
| 12:28:06 | 210 | Left | 749 mm | 23 | +4 mm | +467 mm |
| 12:28:06 | 220 (alternate tanks) | Right | 907 mm | 27 | +11 mm | +202 mm |
| 12:26:06 | 240 | Right | 685 mm | 23 | +1 mm | +425 mm |
| 12:28:06 | 240 | Right | 532 mm | 20 | −1 mm | +576 mm |
| 12:28:08 | 240 | Right | 523 mm | 20 | +8 mm | +587 mm |
| 12:28:06 | 380 | Left | 872 mm | 25 | +4 mm | +344 mm |
| 12:28:06 | 680 | Left | 858 mm | 25 | +18 mm | +358 mm |

Does precision matter? Consider the suit standing at the planned
takeoff point. Its radius is 15 cm and the [hand](../../crates/engine-rapier/src/spaceling/grip.rs)
can reach 65 cm from its center.

- With the valve closed, every plank moved less than 1 mm. Even the
  nearest one was 92 cm from the suit center.
- Using all 30 ticks put the plank inside the space needed by the
  suit in nine visits. The 220-tick visit still left room.
- With pilot timing, the hand could reach the near face 38–42 cm
  away. All ten pilots returned, gripped the plank, flew it up and
  stood on it.

The first two checks compare geometry at the intended takeoff.
Changing where the pilot stands changes the answer.

### Two pieces can stop in different places

In a [shared physics test](../../crates/engine-rapier/src/spaceling/tests/stand/freight.rs),
the loose plank sometimes slid far enough to meet the goal while
the deck still overlapped its starting position. That happened in
26 of 408 trials with a cutoff based on the plank alone. Checking
the estimated deck stop with half a tick of travel in reserve gave
408 clean stops. The largest miss was 67 mm.

That comparison used marks every centimeter from 0.50 to 1.00 m
in both directions. The four banks had frame angles and tangential
speeds of (0 rad, 0 m/s), (−1 rad, 0 m/s), (0.7 rad, 2 m/s) and
(1.57 rad, −2 m/s). Gravity turned with the frame. The moving banks
translated at constant speed.

## Does the step help?

For each of the ten visits we replayed light, medium and heavy rain
with and without the plank. The pair starts from matching suit and
wood poses at the same tick, one second after the pilot stands on
the step. In the bare control only, we move the plank down to the
far end of the floor just before starting rain. The timer counts
ticks on a perch with runoff at 5 cm above the boots. It follows
the pilot until the event has drained.

| Rain | Bare ledge, mean | With step, mean | Time saved, mean | Least saved in one pair |
| --- | ---: | ---: | ---: | ---: |
| Light | 11.74 s | 0.00 s | 11.74 s | 9.00 s |
| Medium | 23.43 s | 13.33 s | 10.10 s | 2.60 s |
| Heavy | 24.48 s | 16.05 s | 8.43 s | 3.35 s |

All 30 pairs improved. That still holds when counting only up to
the loss of the landing ledge. In one medium shower both pilots
left the original perch after 5.9 seconds. The clock can change
under the plank, and deeper runoff still overtops it.

## Could the pilot skip the sled?

Yes, in all ten visits. In a separate replay we kept the valve shut
and chose a pickup 65 cm beyond the stationary plank. We waited until
the same tick when the powered sled had settled. The pilot had the
same pose and charge and returned at the same time in each pair. The
[loaded flight controller](../../crates/engine-rapier/src/spaceling/jetpack/carry.rs)
steered sideways during the climb. In the 150-tick visit the two
planks started the lift 75 cm apart. The direct pickup finished four
ticks earlier.

Both routes put the pilot on the step within a quarter second of each
other. The direct pickup saved 333–450 ms of motor charge. The suit
charge spent between grip and release differed by less than half a
percentage point of a full pack in every pair.

We started each shower at the powered run's original tick. This time
both pilots kept their plank. Small differences in how the plank and
boots landed could affect exposure.

| Rain | Mean wet time after sled delivery | Mean wet time after direct pickup | Drier route by visit |
| --- | ---: | ---: | --- |
| Light | 0.00 s | 0.00 s | Ten ties |
| Medium | 13.33 s | 13.99 s | Six sled, four direct |
| Heavy | 16.05 s | 15.59 s | Three sled, seven direct |

The game pilot still uses the sled when the marks line up. Direct
pickup was an experimental control. On these open banks the step
accounts for most of the improvement in shelter.

## When does the sled help?

Use the alternate tanks, a 220-tick pause and the 12:28:06 start.
The peg is on the operator's side. As the proof burn ends, add a
fixed plate 30–40 cm ahead of the block's center. Keep the top
1.34 m above the floor and vary the bottom edge. This is a test
fixture. Clock adds no such obstacle during play.

With a 60 cm opening the loaded sled fits and the 90 cm pilot can
reach the peg without crossing the gate. The pilot fires for 27 ticks,
stops the plank 11 mm beyond the 907 mm mark and returns to collect
it. In the direct control the motor stays off. Both pilots take hold
at tick 14649. On the direct lift the plank strikes the plate at
14766. Fourteen ticks later the grip slips. Both pilots reach the
same roof. Only one brings a step.

Start rain at 12:32:20 in both runs. The pilots spend 40 seconds
under the same roof, then move to the same next cell when the
digit changes. Count wet boots for the full 65.4-second shower.

| Rain at the 60 cm opening | Sled | Direct lift |
| --- | ---: | ---: |
| Light | 0.00 s | 10.37 s |
| Medium | 14.20 s | 24.18 s |
| Heavy | 18.62 s | 24.35 s |

We tried openings of 53, 55, 57.5, 60, 62.5, 65, 70, 75, 80, 85,
90 and 100 cm. The sliding plank cleared the plate every time.
The direct lift succeeded once, at 65 cm, when the plank swung
over the top. The pilot using the sled spent less time in water
in 34 of 36 pairs and tied twice. Those are variations on one
visit. At 45 and 50 cm the pilot left the stand intact. With the
peg on the far side, a 60 cm opening also blocked the trip.

### What stopped the hand?

Eight direct lifts exceeded the [grip's 76 cm reach under load](../../crates/engine-rapier/src/spaceling/grip.rs).
The hand checks for obstacles when it closes. After that, the suit
and timber collide with the plate but the joint has no solid forearm.

In the three smallest openings the plank turned under the boots
while both were rising at about 8.5 m/s. At tick 14798 the
[suit](../../crates/engine-rapier/src/spaceling.rs) reported the
held plank as its support. The pilot was tilted 51° and
[released the grip to get up](../../scenarios/clock/src/stranded/flight.rs)
four meters above the floor. None of the 40 open-bank replays
reported support from held wood.

In a separate diagnostic we suppressed that recovery decision for
the three ticks when the plank touched only the suit. All three
pilots carried it to the ledge. It supported their boots for nearly
40 seconds, though the climb was still in progress when rain began.
The runs above use the original shared rules. A change to support
would also have to handle standing on a piece that rests on the floor.

## After the ledge disappears

Keep the first shower after delivery light and start two more light
showers at three-minute intervals, measured from that start. None of
the ten pilots stood on the original plank again. Seven started
looking for it. Six of those searches ended without another step.

In the 240-tick visit starting at 12:28:06, the plank falls onto
a floating branch. By the time the rain drains it has traveled
11.1 m from the old ledge. The [search](../../scenarios/clock/src/stranded/scavenging/repair.rs)
looks one cell (4 m) to either side of the last known position.
The plank is upright, still in the world, 7.1 m beyond that area.

In the 220-tick visit with the alternate tanks, two showers move
the plank 24 m. The pilot flies past it on the way to another log,
cuts a replacement and builds on the hour digit. The minute changes
twice while the step stays put. The pilot leaves, then returns when
rain starts at 12:38:20. The new step supports it for 62.5 seconds.

For this visit only, replay the third storm with the replacement
removed just before rain starts. The pilot chooses another covered
cell on a different digit. Both routes start at the same pose above
the clock. These results compare the pilot's two choices of shelter.

| Third shower | Wet boots on the replacement | Wet boots at the other roof |
| --- | ---: | ---: |
| Light | 0.00 s | 0.00 s |
| Medium | 6.58 s | 9.28 s |
| Heavy | 13.85 s | 13.08 s |

Building gave the pilot another option. In the heaviest rain the
other roof did slightly better. Watch where floating wood travels
and how much runoff reaches each roof before deciding what to recover.

## How often is there a delivery?

These are selected visits with a working stand and a useful target.
To check how much the timing matters, keep the 12:28:06 start and
try waits from 0 through 900 ticks in steps of ten. Watch the first
95 seconds after Falling for a plan, then follow any active delivery.

- With the original tanks, six of 91 timings produced a delivery.
  Four others ran the sled with the block intact.
- With the alternate tanks, one of 91 produced a delivery. Seven
  others ran with the block intact.
- A separate check on the alternate tanks used seeds 52441, 83359,
  107335 and 102911 with waits every 30 ticks over the same range.
  In 124 visits there were 13 ordinary sled runs and no deliveries.

The stand is built before the pilot looks for a destination. The
nozzle determines direction, and very few ledges line up. The pilot
could compare routes earlier, while it can still choose where to set
down the block. Trying that across different duels would tell us
whether the sled can help outside this opening.

## Run the regression tests

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-rapier --lib spaceling::tests::stand
cargo test --locked --profile ci -p scenario-clock --lib step::workshop
```

The tests cover the cut and clamp, missing cargo, clearance above
the deck, a lost and restored roof, and pickup after a digit change.
The Clock gate test uses a 60 cm opening with a 1.40 m top and checks
the sled crossing. The paired rain test checks the first 20 seconds
of the light shower. The larger comparisons were separate replay runs.
