# A plank for the rain

The pilot wants a step on a sheltered digit. It surveys the climb
before fetching the motor and checks it again after the proof burn.
A clear path means it can pick up the plank right where it cuts it.
A low obstruction can justify spending the rest of the charge to
slide the plank to a better launch point. Without a useful trip the
pilot leaves the tested stand pegged to the bank.

## Watch one delivery

Set Clock to 4∶3, seed 3268, 24-hour time starting at 12:28:06.
Disable automatic events and advance one second per 60 physics ticks.

1. Preview Tanks and let it finish. Wait 240 ticks (4 seconds).
2. Preview light rain. After it drains, preview Evergreen. Let it grow
   for 600 ticks, then preview Falling.
3. Keep the clock running. Watch the pilot pull the peg and saw through
   the block. The minute digit loses its ledge at 12:31 and offers
   another at 12:32.
4. Once the pilot has landed on the plank, wait a second and preview
   another light shower.

With the tanks from [a67bfa12](https://github.com/aortez/space-wars/commit/a67bfa1203b489c25615e7ee6647a1bcf980281f),
the deck stays put. The pilot returns to collect the same 30 kg
plank and flies it about 28.5 m up. One jump puts its boots 49 cm
above the ledge. At 12:33 the ledge disappears, the pilot flies
clear and the plank falls.

The [running tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/freight.rs)
use a 150-tick wait for the open lift, 240 for a low gate and a
220-tick opening for the alternate tank landing in
[#1089](https://github.com/aortez/space-wars/pull/1089/commits/d39309275f9bf5853c9c82b3e3bb6d5b62ab889b).
The gate is a test obstacle. The pilot receives no instructions about
the route, destination, burn or minute changes.

## Work backward from the ledge

1. **Survey both sides.** At the proposed stand, the
   [pilot](../../scenarios/clock/src/stranded/workshop/freight/survey.rs)
   checks covered cells, the space for a loaded climb, the landing
   beside the plank and the energy to clear the lip with a reserve.
   It rejects wet pickups and nearby crows. It prefers a direct lift,
   then uses what it knows about the shelter and the crossing distance.
   The pilot can go around an upright motor to tip it toward the
   side that leaves the climb open. The first block still has to
   reach the floor before this survey.
2. **Check the mount.** After the proof burn, the mounted engine
   constrains the pilot to one side. The pilot needs room to refit
   the motor on the bottom piece and reach the peg. For a direct
   lift it can leave the deck where it is, even with a blocked
   runway. A powered trip needs two meters of clear floor ahead of
   the deck for the run and braking. The pilot checks the whole lane
   before pulling the peg and again when returning to the controls.
   A temporary blockage can leave the rig pinned or the load waiting.
3. **Make the load.** The [saw](../../crates/engine-rapier/src/spaceling/joinery/freight.rs)
   must stay in reach above the casing for one second. The 75 kg
   block becomes a 50 × 20 cm plank and a 45 kg deck measuring 50 × 30 cm.
   The plank keeps the original body ID. The deck uses the tree's
   spare cut, which could otherwise make a cleat. Both pieces inherit
   the original velocity field. The clamp stays in place on the lower
   piece, holding the 37.5 kg engine. Friction carries the loose plank.
4. **Decide whether to fire.** The pilot checks the actual plank
   and motor after cutting. A direct pickup has the plank at the
   original mark and the pilot 65 cm from its center, with 40 cm
   between the suit centerline and the near end. If the climb is
   obstructed the pilot considers a launch near the lip or a full
   meter away. A powered trip must clear the deck’s starting footprint.
   At 60 Hz the [sled](../../crates/engine-rapier/src/spaceling/joinery/sled.rs)
   compares the predicted stop on closing the valve now with the stop
   after one more tick of thrust. It uses actual plank speed relative
   to the bank, local gravity, surface friction and mass-weighted
   damping. There is no powered brake or correction after cutoff.
5. **Come back for the plank.** Either pickup needs 15 consecutive ticks
   within 70 mm of the mark, at most 0.05 m/s and 0.25 rad/s, level
   and supported on the deck. Losing footing during a direct pickup
   restarts the observation. Only ignition requires half a second
   left in the work period. The [navigation goal](../../crates/engine-rapier/src/navigation.rs)
   expires after two seconds. The pilot can leave the parked sled.
   On return it checks the plank, walks into reach and uses the
   [usual grip, ascent and step](../../scenarios/clock/src/stranded/scavenging/step.rs).
   The engine stays behind. The pilot remembers the step as shelter.

### When the digit changes

A pilot that saw the minute turn avoids committing to a pickup on
that digit during the last 15 seconds of the minute. It estimates
elapsed time from the simulation, so a paused or accelerated display
can surprise it. A new surface must offer cover at the same cell
and allow a safe takeoff. Until ignition the pilot can reconsider
the route. After ignition the pickup mark stays fixed. If the digit
turns during coasting, the pilot watches the plank settle at that
mark. If the ledge disappears before the pilot closes its hand, the
plank can wait on the deck for another attempt. A pilot that has
crossed the room can land to recharge on the way back.

With the same start and a 680-tick pause before the first rain, the
roof disappears during the refit. The pilot leaves the plank on the
stationary deck. When cover returns it checks the original load and
lifts directly. A displaced load, unsafe launch or broken mounting can
still end the attempt.

In `spacewars-cli clock state --json`, follow
`stranded.spaceling.workshop.delivery`. The first survey is provisional.
The chosen `route` is `direct` or `sled`. Positive `error_mm` means
past the mark toward the pilot's pickup. Only a motor run sets
`travel_mm`. The pilot can wait for a missing cell in
`awaiting-ledge` or leave a settled load in `awaiting-pickup`.
At `parked` the hand takes over. Check the support under the boots
to tell whether the plank actually became a step.

## Comparing the two routes

Start at 12:28:06. For seed 3268, vary the delay before rain from
0 to 900 ticks in steps of ten. For four more seeds with the alternate
tanks, use steps of 30 ticks over the same range. Allow 95 seconds
after Falling for a stand proposal. Follow those attempts through
pickup and require the original plank to support the pilot on the
destination ledge.

| Tanks | Seed | Starts | Deliveries at `ccc596cf` | With the survey |
| --- | --- | ---: | ---: | ---: |
| a67bfa12 | 3268 | 91 | 6 | 10 |
| d3930927 | 3268 | 91 | 1 | 10 |
| d3930927 | 52441, 83359, 107335, 102911 | 124 | 0 | 13 |

All 33 deliveries were direct. They include 24 openings where the
earlier pilot sent an intact block down the bank without a delivery.
Two more pilots had been unable to complete the return flight after
landing on the loose motor. They can now step off it. These are
replays of particular tank duels. Most starts still produce no
workshop, and none of the natural sites here needed propulsion.

For a controlled obstruction, put a 10 cm wide plate 30 cm ahead of
the timber center just after the proof burn. Keep the top at 1.34 m.
Repeat the 240-tick opening above and the 220-tick alternate with
14 clearances each. At 45 and 50 cm both pilots kept the stand
intact. At all 12 tested heights from 53 cm to 1 m the pilot fired,
collected the load and stood on it. Nothing touched the gate through
delivery. A direct pickup saved all 500 ms left after the test.

| Tank landing | Ticks of thrust | Deck travel | Plank error | Burn left |
| --- | ---: | ---: | ---: | ---: |
| a67bfa12 | 28 | 976 mm | −21 mm | 33 ms |
| d3930927 | 27 | 916 mm | +12 mm | 50 ms |

## Does walking recovery change the result?

Run the same 306 starts with the [new walking
rate](spacelings.md#walking-jumping-and-jetpack-charge). The same 33
pilots deliver a plank. The gate choices, burns and stopping errors
above also hold. The extra energy belongs to the suit. It cannot
refill the salvaged motor.

We compared `3194a43c` with the walking change. Each version got
114 pairs of showers. We used the 33 deliveries above, three other
starts for seed 3268 with the original tanks (12:26:06 and 12:28:08
with a 240-tick wait, 12:28:09 with 150), and both 60 cm gate visits.
Each got light, medium and heavy rain. We kept the same rain tick
across versions, at least a second after both landings. In each pair
we matched the clock, perch, boot support and suit and plank motions.
Only in the bare replay did we move the plank to the floor just
before rain. Count runoff reaching 5 cm above the boots on a perch
until drainage ends, including any change of shelter.

| Rain | Mean wet time on bare ledges with walking recovery | With the plank | Drier with the plank |
| --- | ---: | ---: | ---: |
| Light | 11.00 s | 0.00 s | 38 of 38 |
| Medium | 22.26 s | 13.69 s | 37 of 38 |
| Heavy | 23.53 s | 16.89 s | 38 of 38 |

Before the change every pair improved, averaging 8.78 seconds saved.
With walking recovery the average was 8.74 seconds. In the 12:26:06
medium shower at tick 11,732 both pilots left the original ledge
after 354 ticks and chose the same higher cell. Runoff there left the
builder wet for 1,131 ticks and its bare comparison wet for 1,127.
That four-tick loss is about 0.07 seconds. These comparisons measure
the value of keeping the wood after delivery. They do not measure
the chance of reaching a workshop in a random game.

### Repeating the alternate duels

With [the revised tanks](https://github.com/aortez/space-wars/pull/1089)
at `4e243cd9`, replay just the 215 alternate starts. The earlier
pilot from `ccc596cf` made one delivery. Planning the pickup brought
that to 18, and walking recovery kept the same 18. Ten used seed
3268, six used 83359 and two used 102911. Changing the tank revision
altered the openings for seeds 107335 and 52441. None of the 62 starts
with those seeds produced a stand. The 14 gate results for seed
3268 held.

Repeat the three rain amounts on the 18 deliveries and the 60 cm
gate. Keeping the plank helped in all 57 pairs under both recharge
rules. The mean time saved was 8.58 seconds before walking recovery
and 8.62 seconds after. All 19 visits also appear in the earlier
comparison. Their wet times matched on both tank revisions.

## Earlier experiments with a powered delivery

The following comparisons through the timing survey used
`ccc596cf`, when the pilot first looked for a destination after
committing to a sled. They explain why it now checks the lift first.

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

Those were selected visits with a working stand and a useful target.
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

## Run the regression tests

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-rapier --lib spaceling::tests::stand
cargo test --locked --profile ci -p scenario-clock --lib step::workshop
```

The tests cover the cut and clamp, a displaced load, a change of
route before ignition, a lost and restored roof, an intact stand
without a delivery, and pickup after a digit change.
The Clock gate test uses a 60 cm opening with a 1.40 m top and checks
the sled crossing. The paired rain test checks the first 20 seconds
of the light shower. The larger comparisons were separate replay runs.
