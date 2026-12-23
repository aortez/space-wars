# From test stand to rocket sled

The original 12:28:06 example below used earlier tank physics.
For a working opening after the tank changes, see the
[Clock visits](spaceling-visits.md).

A stranded pilot can recover the auxiliary engine from its escape
pod, fasten it to a block cut from a tree and fire it. The test
succeeds when the same engine and block stay joined to the floor
through half a second of thrust. The pilot must be clear of the
stand and the nozzle must have room to vent. The pilot surveys
both sides of the block before fetching the motor. If a covered
ledge offers a useful [place for a plank](spaceling-freight.md),
the pilot can refit the stand, cut a step and lift it from the bank.
A blocked lift can justify [sending the sled](#turning-the-stand-into-a-sled)
to a better pickup. If neither route works, the pilot can look for
[two branches above the flood line](spaceling-loft.md) or timber
to [build a home on the bank](spaceling-house.md).
Without a job the stand stays anchored.

## Watch the nozzle

Start Clock at 12:28:06 in 24-hour mode at 4:3, seed 3268, with
automatic events off. Advance the reading once every 60 physics ticks.
Preview Tanks and wait for it to finish. After 540 more ticks, preview
light rain. Let the shower drain, preview Evergreen, then preview
Falling after 600 ticks of growth. The [running proof burn](../../scenarios/clock/src/stranded/tests/wood/step/workshop.rs)
now uses seed 12775 with this schedule. The pilot chooses the wood
and does the work.

With the tank physics from [a67bfa12](https://github.com/aortez/space-wars/commit/a67bfa1203b489c25615e7ee6647a1bcf980281f),
the engine lands near the middle of the floor's right half. Rain shifts
it a little. Then a falling digit hits it and knocks it nearly three
meters to the left, turning the nozzle to the right.

| Tick | What happens |
| ---: | --- |
| 2,045 | The engine separates as the hills take the open pod down. |
| 7,389 | A digit catches the engine. |
| 8,287 | The pilot cuts a 75 kg block from fallen wood. |
| 8,592 | It begins pegging the delivered block to the floor. |
| 8,652 | It flies back toward the last place it saw its pod. |
| 8,829 | It takes hold of the nozzle. The stand is nearly 20 m away. |
| 9,202 | After walking backward, it lifts the engine over the block. |
| 9,395 | The clamp takes the weight on the right face. The hand opens. |
| 9,531–9,560 | The pilot fires 30 ticks with a clear exhaust path. |

With [the tank changes in #1089](https://github.com/aortez/space-wars/pull/1089/commits/f307f03e46995278e70c0d0ef9fde631917f4e50)
and the same inputs, the nozzle stays on the left. The pilot carries
the engine in front, walks straight to the near face and fires from
the other side. The [controller](../../scenarios/clock/src/stranded/workshop.rs)
uses the angle it sees on arrival to choose its route.

## Bringing both halves home

Try the same opening with seed 41660. The pilot cannot drag a
320 kg branch, so it saws through the wood. Foliage stays with
the tip. The pilot hauls that 245 kg piece about four meters along
the floor and lets it settle.

The [return trip](../../scenarios/clock/src/stranded/scavenging.rs)
starts with a memory of the cut and the ID of the 75 kg block
left behind. The pilot checks its lifting capacity, fuel budget
and clearance over the tip. If it can reach the engine from a
suitable landing, it goes back for the block. If the wood has rolled
too far, it gives up. Here the block lands four meters past the tip. The
pilot pegs it down, retrieves the engine on its third trip and
fires. The tip stays where the pilot put it until the pilot has a
use for it. In this opening it becomes the foot of the wall.

The same problem comes up on #1089 with seed 41647 and a wait of
900 ticks. This time the peg lies just beyond arm's reach. The
pilot steps six centimeters closer and tries again. The [test](../../scenarios/clock/src/stranded/tests/wood/step/workshop.rs)
chooses an opening with a loose engine before any trees grow and
follows the original three bodies through the firing.

## Where the parts come from

- The [pod](../../scenarios/clock/src/events/tanks/pod.rs) weighs
  790 kg including the 37.5 kg engine. The engine sits at its center
  of mass. Both pieces keep the original velocity and spin. The shell
  loses the mass and inertia of the engine, and its open outline lets
  the engine out. A tipped pod or a blocked hatch takes it away. A
  pilot thrown clear without a pod has no engine to collect.
- The pilot remembers the release location and searches with the
  shared hand's sight and reach. It looks for dry footing inside
  the frame, away from crows. If there is no room beyond the motor,
  it can land on the near side. It only starts after delivering
  a cut block to the floor in quiet weather. It leaves timber used for
  [shelter](spaceling-salvage.md) in place.
- The [stand](../../crates/engine-rapier/src/spaceling/joinery/stand.rs)
  needs a block resting on the same surface as the pilot. The peg
  takes a second to set. The hand lets the engine swing, then presses
  it against the wood. Both ends of the mounting face must fit within
  1 cm of the wood for 18 consecutive ticks. Fastening preserves the
  pose of each part. The peg and clamp are breakable connections in
  the timber. They cost no separate inventory.
- The [engine](../../crates/engine-rapier/src/thruster.rs) pushes
  along its own axis at 1.8 kN. It has one second of burn time at
  constant mass. The nozzle points up on the stand. Before each
  pulse Clock checks that the floor is closed and no event has
  started, even on that tick. The shared test checks both joints,
  steady footing, an empty hand, at least 2 m of separation and
  1.5 m of clear exhaust path.
  The host clears the casing's applied force after each physics step.

The same [suit and hand](../../crates/engine-rapier/src/spaceling.rs)
carry both loads. The [shared test](../../crates/engine-rapier/src/spaceling/tests/stand.rs)
also runs from either side on tilted, moving ground. Clock supplies
the job, weather and memory. Only Clock currently chooses this job.

## How often it worked

We tried seed 3268 with waits of 0 through 900 ticks in steps of
30 after Tanks. Everything else stayed the same. We watched for
60 seconds from the start of Falling. Each column represents the
same 31 starts. The first two use tank physics from a67bfa12.
In each pair, the first run leaves the engine inside the pod.

| Outcome | Before | With engine | Before on #1089 | With engine on #1089 |
| --- | ---: | ---: | ---: | ---: |
| Delivered wood on the floor | 10 | 5 | 6 | 2 |
| Completed a firing | 0 | 5 | 0 | 2 |
| Pilot died or left before delivering | 13 | 13 | 13 | 13 |

On a67bfa12 the successful waits were 150, 210, 240, 360 and 540
ticks. On #1089 they were 450 and 540. This measures sensitivity
to weather timing in one opening. It gives no estimate of the chance
of a firing in a normal clock run.

Adding the loose part changes how the scene plays out before the
pilot starts building. We replayed both sets with the part present
and the workshop decisions disabled. All 62 first-trip outcomes
matched the runs with decisions enabled. Of the 13 pilots still
present without a delivery here, seven saw no free piece at any
search, four found none at rest, one lacked a clear route and one
was still approaching. The biggest obstacle is getting usable wood
to a site.

We also replayed the [55 earlier openings](spaceling-base.md#how-often-did-the-pilot-find-a-second-site)
with a 180-tick wait. On a67bfa12 none of 21 pods released an
engine. The other 34 pilots had no pod. All 55 first-trip outcomes
matched, including nine digit steps and twelve floor deliveries.
On #1089 two pods released an engine. With seed 1522 at 06:55:50
a floor delivery replaced a digit step, and at 20:50:50 a pilot
left early after failing to find a landing. Neither built a stand.

### A second set of openings

Starting at seed 40000, take the first 96 seeds for which either
side can roll a pod and a stranded ending in the presence of a
winner. Run the same 12:28:06 schedule with a 540-tick wait.
On a67bfa12 the pilots left 48 pods and 10 engines came loose.
On #1089 there were 49 pods and 13 loose engines. Repeat just
the openings with loose engines at waits of 0, 180, 360, 720
and 900 ticks. That gives six visits per engine.

We used this set to develop the return trip. Before it, none of
these pilots fired. With it, seed 41660 fired at 540 and 900 ticks,
and on #1089 seed 41647 fired at 900 ticks.

We replayed all 479 starts above with the engine present, once
with the first version of the controller and once with the return
trip and the small step toward the peg. Every first delivery
matched. Only those three visits changed their later outcome.

### A check with new seeds

With the behavior fixed, take the first 192 qualifying seeds starting
at 50000. Use the same single 540-tick wait for both tank revisions.
For the seed filter, use the Tanks event seed and pair each side's
[ejection and ending rolls](../../scenarios/clock/src/events/tanks/survivor.rs).
Keep the opening if either side rolls a pod and its ending would
strand the pilot with a winner in view. Which side actually loses
and whether the hatch is clear depend on the duel.

| Reached this point | On a67bfa12 | On #1089 |
| --- | ---: | ---: |
| Openings tested | 192 | 192 |
| Stranded pilot with a pod | 98 | 97 |
| Released engine | 25 | 25 |
| Started a wood trip with an engine available | 4 | 3 |
| Delivered wood with an engine available | 2 | 3 |
| Finished the engine test | 0 | 2 |

Of the 25 pilots with a loose engine on a67bfa12, ten died and
eight left for lack of a landing before their first wood trip.
The two deliveries were a 210 kg branch and a 245 kg tip. Neither
pilot brought a bare block to a usable site. On #1089, twelve died
and five left without a landing. Seed 52115 took three trips and
seed 52441 took two. Both fired. Each column uses a selected set
of openings and a scripted sequence of events. A working stand
is rare even under those conditions.

## Checks and limits

Run `spacewars-cli clock state --json` against a running client.
When a pod releases an engine, `stranded.spaceling.workshop` reports
its ID, the chosen timber ID when available, the stage, milliseconds
of burn time left and whether the last step applied thrust.
At sled ignition `travel_mm` starts at zero. It records signed
displacement up to the end of the attempt. `tested` marks a
successful proof burn. The provisional `delivery` helps with the
fetch. The pilot surveys again at the tested stand. Follow
`delivery.route` for a direct lift or a sled run. The pilot can leave
a settled load at `awaiting-pickup`. Either route reaches `parked`
when the pilot takes the plank. A direct lift leaves `travel_mm` unset.

A new event, lost grip or broken mounting can stop the job. The
pilot allows 30 seconds for building and testing the stand, then
up to 30 seconds for one conversion attempt after its usual pause.
When the pilot leaves, the engine and its fastenings go with it.
The wood belongs to the tree and stays behind.

### Reading the load

The isolated rig reads about 1.82 kN of extra clamp shear during the
burn. A Clock offcut inherits [four extra solver iterations](../../scenarios/clock/src/evergreen/physics.rs).
The [connection load calculation](material-connection-loads.md#limits)
assumes the world's four iterations, while the timber's group takes
eight. In a separate fixed-floor check, asking for zero, two and four
extra iterations gave mean added shear of 1.82, 1.20 and 0.90 kN.
The engine applied the same force each time.

We also checked joint loads in the [matched runs](#does-the-engine-do-the-work).
We ran the peg and clamp loads through the [material law](../../crates/engine-material/src/sustained.rs)
again with twice the reported forces and moments, from attachment
until release or the end of the observation. The peg takes the
resultant force. The clamp takes axial force. Both take bending
moment. We tracked the upright mount and low mount separately.
Peak stress reached 84.4% of the peg's limit, 14.0% of the upright
mount's and 17.3% of the low mount's. None lost strength. Clock
still uses the original load readings when it decides damage.

## Turning the stand into a sled

The same engine has 0.5 seconds left at 1.8 kN, or 0.9 kN·s of
impulse. The timber and engine together weigh 2.025 kN in [surface
gravity](world-scale.md). The engine cannot lift the pair, even
without a rider. It can push them along a floor.

The [pilot](../../scenarios/clock/src/stranded/workshop/sled.rs)
checks for a useful destination. A powered run needs two meters
of clear floor ahead of the block, space for
the exhaust and walking room on the operator's side. It checks the
full height of the load along the run, including any tilt while
the peg is still flexing. A [low opening](spaceling-freight.md#when-does-the-sled-help)
can admit the sled even when the pilot cannot lift through it. If the peg is at the far end the pilot also
needs 3.2 m of headroom for the jumps across and back. A blocked
runway still allows a direct lift with clear working space.

1. Take the load in the hand before releasing the clamp. Pull back,
   then let go as the casing starts to turn. Gravity and the floor
   bring the motor down on its side.
2. Nudge the casing with a boot and ease off at contact. The motor
   needs to rest on the floor with both corners of its flat end
   against the timber for 18 ticks. This puts thrust through the
   new clamp close to the floor.
3. Reach the head of the peg from its own end of the block. Hop over
   if needed, pull for a second and return to the nozzle side. The
   hops use the usual jump, a brief jetpack burn and air steering.
4. Saw the plank, step clear and watch the load settle. The [shared launch
   check](../../crates/engine-rapier/src/spaceling/joinery/sled.rs)
   requires a level block, a low end mount and an empty hand.
   Each pulse checks footing, alignment, the clamp, the operator's
   position, the runway and the space behind the nozzle. An obstacle
   can cut power mid-run. A moving sled still has to coast to a stop.

The wall clock keeps advancing. In the 3268 visit above the hand
takes the motor at tick 9,874, the low clamp closes at 9,979 and
the peg comes out at 10,123. The pilot makes two crossings because
the peg is on the far side. With the [other tank stance](https://github.com/aortez/space-wars/pull/1089/commits/d39309275f9bf5853c9c82b3e3bb6d5b62ab889b)
the pilot can already reach the peg and skips both jumps.

| Seed 3268, wait 540 ticks | Far peg on a67bfa12 | Near peg on #1089 |
| --- | ---: | ---: |
| Powered ticks | 10,295–10,324 | 9,950–9,979 |
| Direction | Left | Right |
| Travel under power | 786 mm | 731 mm |
| Travel while coasting | 424 mm | 356 mm |
| Distance at rest | 1.210 m | 1.087 m |
| Parked at tick | 10,356 | 10,009 |

The following measurements record the development of the motor
and sled with intact blocks. The [transport comparison](spaceling-freight.md#comparing-the-two-routes)
covers the pilot deciding when to fire for a real delivery.

### When the engine lands on end

We kept the same [seed filter](#a-check-with-new-seeds), start time
of 12:28:06 and 540-tick wait before rain. We stopped after Tanks
if no engine came loose. Otherwise we followed the attempt for up
to 90 seconds from Falling. For these checks and the sled results,
#1089 means d3930927.

The first 256 qualifying seeds from 80000 exposed a stalled pickup.
In seed 83359 on #1089 the engine was standing on its nozzle. The
pilot could see it but could not take the usual hauling grip.

The pilot now [pulls a high corner](../../scenarios/clock/src/stranded/workshop/turn.rs)
and steps back, just as it does when freeing the motor from the
upright clamp. This needs a settled casing, an open lane and room
to back up. Once the engine lies flat the pilot approaches the
nozzle again. The [pickup test](../../scenarios/clock/src/stranded/tests/wood/step/workshop/sled.rs)
exercises both end-on landings. In the [leaning engine test](../../scenarios/clock/src/stranded/tests/wood/step/workshop/pickup.rs)
a 22 mm chip props up either corner. The pilot reaches for the actual
high end, measures rotation from the start of the pull and lets go
if the loose casing lifts off the floor.

Replaying those 256 seeds on both revisions changed just one
outcome. The pilot in 83359 tipped the engine, crossed over it,
brought it back 16 m, fired the stand and drove the block 1.210 m.
The first two columns include that repair. We then tried the first
512 qualifying seeds from 100000 with the same behavior. The table
records both sets before the [recharge stop](#a-stop-on-the-way-to-the-pod).

| Reached this point | First set, a67bfa12 | First set, #1089 | New set, a67bfa12 | New set, #1089 |
| --- | ---: | ---: | ---: | ---: |
| Openings tested | 256 | 256 | 512 | 512 |
| Stranded pilot with a pod | 140 | 143 | 274 | 265 |
| Released engine | 17 | 26 | 50 | 41 |
| Started a wood trip with an engine available | 2 | 9 | 4 | 3 |
| Delivered wood with an engine available | 0 | 5 | 4 | 2 |
| Pegged a block | 0 | 1 | 0 | 1 |
| Tested the engine and parked the sled | 0 | 1 | 0 | 1 |

In the new set the pilot in 107335 on #1089 could reach the peg
directly. The block traveled 734 mm under power and 358 mm more
as it coasted. The two revisions replay the same selected duels
with scripted weather.

We followed all 91 pilots who had a loose engine in the new set.

- Before a wood trip could start, 37 pilots ran out of landing
  options and left by beam. Another 33 died.
- Of the 21 others, two never found loose wood touching the floor,
  eleven found resting wood but no clear haul route, and one found a
  route but could not reach the pickup.
- Seven began a trip. One abandoned it and four finished with a
  220 kg branch or a 245 kg tip. Two delivered a bare 75 kg block.
  In 102911 on #1089 the direct trip back to the pod needed 106%
  of a full pack including the landing reserve. In 107335 the pilot
  made three trips and launched the sled.

### A stop on the way to the pod

The engine in 102911 landed 60.9 m from the bench. The pilot now
tries the near side when flying past the engine would take more
than a full pack. If it still needs a stop, it looks for the same
[dry foothold](../../scenarios/clock/src/stranded/scavenging.rs)
it uses on a long trip for wood. A crow near the stop rules it out.

The [plan](../../scenarios/clock/src/stranded/workshop.rs) has to
allow time for the walk back. The pilot estimates flight time,
including acceleration and braking on both legs, and how much it
needs to recharge. It allows a second to find a grip and five seconds
for the final approach, clamp, retreat and test. With the engine
in hand it adjusts its walking speed to the distance and time left.
If it has to walk backward, it allows three more seconds to lift the
engine over the block. Both firings need enough time left for the
whole half second before the valve opens.

In 102911 the pilot landed halfway at 47% charge. It took off again
0.7 seconds later at 64% and reached the engine with 11% left.
It tipped the casing, crossed to the nozzle and walked back at up
to 4.6 m/s. From starting the peg to finishing the proof burn took
29.1 seconds. The sled then traveled 731 mm under power and 356 mm
after cutoff.

The [running tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop.rs)
move the loose engine before the pilot makes its plan. They check
60 m pickups with the engine standing on either end, a crow at the
stop and a 75 m gap where both flights are possible but the pilot
leaves the wood unpegged. A delayed retreat checks that the pilot
saves its charge. The seed replays leave every body where it lands.

We replayed all 1,536 starts in the table. The only recorded outcome
that changed was 102911 on #1089. Both 75 kg deliveries in the new
set now led to a launch. We used that visit to develop the route,
so the improvement describes these replays only.

### Where the return trip runs out of time

We also varied the gap on the 3268 floor with the original tanks.
We placed the loose engine at rest on each of its four faces and
kept the same block and pilot. The first plan allowed equal time
for a forward carry and a backward carry. Reserving the extra time
for the lift changed twelve outcomes. The 30-second limit stayed
the same.

| Engine to block | Parked before | Parked with time for the lift |
| --- | ---: | ---: |
| 50, 55, 57, 58, 60 and 62 m | 12 of 24 | 24 of 24 |
| 65 m | 2 of 4 | 2 of 4 |
| 69 m | 1 of 4 | 1 of 4 |
| 70 and 75 m | 0 of 8 | 0 of 8 |

At 65 m both backward carries still ran out of time. At 69 m only
the flat engine that could be carried forward made it. At the two
longest distances the pilot declined every trip before pegging the
wood. Orientation becomes clear when the pilot sees the casing, so
the estimate at the bench can still be optimistic.

### Does the engine do the work?

We repeated the twelve visits that had already produced a successful
test firing, seven on a67bfa12 and five on #1089, plus 83359, 102911
and 107335 on #1089. For each visit we ran a control with the
horizontal valve held shut. The pilot, motor and block had identical poses and
velocities at the launch decision in each pair. Settling during the
refit shifted the block by up to 13 mm before that decision. We
excluded that shift from the distance.

- All fifteen unpowered blocks stayed still for the next 90 ticks.
  Each engine kept its last half-second of charge.
- All fifteen powered blocks traveled 1.087–1.211 m. Peak speed
  was 2.73–2.93 m/s. The largest change in block angle during a
  run was 0.11°. Eight pilots crossed twice and seven could reach
  the peg directly.
- The [running regression](../../scenarios/clock/src/stranded/tests/wood/step/workshop/sled.rs)
  also stops one pilot just before ignition. It follows the original
  block for 90 ticks and checks that the charge stays in the casing.

Distance is forward displacement from ignition in the frame of the
starting surface. A successful run needs at least one block length
and 15 consecutive ticks resting upright on that surface with the
motor attached. In the shared test the entire bank moves at 2 m/s
and the frame is rotated by 0.7 radians. The bank's own travel earns
no distance.

### Why one sled travels another 12 cm

All eight far-peg runs traveled about 1.21 m. All seven near-peg runs
traveled about 1.09 m. The pilot is out of the way in both cases.
The difference shows up under the casing.

Across all fifteen runs, the timber tilted about 0.44° while
pegged, with opposite slopes depending on the peg's position. The
pilot clamps the motor while it rests on the floor. When the peg
comes out, the timber settles and takes the casing with it. The
same pattern held in the floor contacts across both revisions.

| During the 30 powered ticks | Far peg | Near peg |
| --- | ---: | ---: |
| Average share of upward contact impulse on the casing | 0% | 41% |
| Peak speed, mean across runs | 2.93 m/s | 2.73 m/s |
| Mean distance at rest | 1.211 m | 1.090 m |

On the longer runs the casing cleared the floor by about 1 mm.
On the shorter runs it slid against the floor. The ratio of sliding
friction to normal impulse was 0.575 at the casing and 0.500 at
the wood. The horizontal thrust impulse was about 0.900 kN·s in
both groups.

As a check, we estimated motion along the floor for one second.
At each tick we used the measured motor angle, the share of
[contact impulse](../../crates/engine-rapier/src/world.rs) on each
part, the two friction ratios and the
[timber's damping](../../crates/engine-rapier/src/tree/structure.rs).
We estimated the normal force from weight and vertical thrust.
With those inputs a sliding mass of 112.5 kg gave mean distances
of 1.200 m and 1.081 m. That accounts for 119 mm of separation
against 120 mm measured. These are estimates for this particular
solver and fit. A one-millimeter clearance is sensitive to both.

These runs used intact blocks. The [loaded runs](spaceling-freight.md)
let the pilot choose a pickup and close the valve early. The engine
stays on the timber until the pilot leaves. The sled still travels
straight, without a rider or a way to refuel.

## Run the checks

From the repository root, run the shared tests and the Clock visits.

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-rapier --lib thruster::tests
cargo test --locked --profile ci -p engine-rapier --lib spaceling::tests::stand
cargo test --locked --profile ci -p scenario-clock --lib events::tanks::pod
cargo test --locked --profile ci -p scenario-clock --lib step::workshop
```
