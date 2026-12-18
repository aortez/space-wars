# Rebuilding after a digit change

At six o’clock the 5 disappears. Its wooden step falls with the little
block still attached. After the drain, the pilot finds both pieces,
opens the joint by hand and makes two trips up the 6. The pilot leaves
the rebuilt step unattended through a downpour. In a later light shower
the same piece of timber gives it 55 seconds of dry footing.

The two trips do different jobs. With [one lift](#what-the-second-trip-buys),
the pilot can hold a loose board down by standing on it. With
two, it can leave the board in a flood and use it again if the
better shelter disappears. In [780 visits](#how-often-did-the-pilot-get-its-step-back)
the pilot put the original step back on a ledge 218 times and
finished the brace 64 times. The [extra shower](#another-shower-after-the-repair)
tests when the spare was worth building.

## What survives the fall

The [brace](spaceling-joinery.md) has two connections. A peg into a
particular surface goes with that surface, even when the next digit
lights the same cell. The seam between the two boards can survive.
The pilot forgets the old footing and its water readings. For
[salvage](../../scenarios/clock/src/stranded/scavenging/salvage.rs)
it remembers the last location and identities of the step and block
it fastened. Rain still falling or water halfway up the suit on the
floor below can erase that lead.

1. **Search.** When a support disappears, shorten the next watch to at
   most two seconds. Finish any flight or walk first. Ordinary repairs
   take priority. Try once to reach the fallen pair if the new digit
   offers a similar recess or the pilot has measured another site.
   Search up to one cell each way. The shared
   [hand](../../crates/engine-rapier/src/spaceling/grip.rs) has to see
   the step within 2 m. A missing or unreachable pair costs time
   without spending another log.
2. **Open the seam.** Check the loaded route and leave enough charge to
   divert while boarding the short block. Stand on it, face the step
   and hold a free hand at the joint for a second. The shared
   [joinery](../../crates/engine-rapier/src/spaceling/joinery.rs)
   checks the fit, support, reach, direction and live joint again.
   Both pieces must rest together on the same surface with no other
   joint on either one. This can be the floor or a level bank resting
   on it, up to the usual 0.65 m flight clearance. Opening the seam
   preserves both bodies, their poses and velocities.
   Rain on the last tick can still interrupt the job.
3. **Carry the step.** Grip it on that side, fly it up, let go and
   jump onto it. The pilot earns a new shelter record only by standing
   there in rain. It can start measuring runoff at the actual height
   of a step on a shelf that has never seen rain.
4. **Go back for the block.** After a two-second pause, with full
   charge and the other refuge still supported, return to the last
   sighting and check the block and route again. The old block hangs
   from a corner. Either end of a broad, flat step will do. Land on
   the step, walk the block out past the edge and release it so it
   swings down beside the step. Jump onto it,
   turn back and [fit both joints](../../scenarios/clock/src/stranded/scavenging/step/brace.rs).
   Return to the higher refuge if it is still usable.

## Keeping a way out

A second step helps on both legs of a search. When it lies across the
descent, the [flight controller](../../scenarios/clock/src/stranded/flight.rs)
starts braking before the boots cross its edge. For a low flight through
fallen branches the pilot can land upstairs first, recharge and approach
from above. The pilot still has to pay for the climb and both crossings.

In rain the pilot can finish a delivery over a dry lip. Below the lip it
lets go and looks for shelter. If the storm catches the second lift, the
pilot can land on the recovered step and recharge. It heads upstairs if
the higher step has stayed dry before or if a round trip fits in one
charge and that step has yet to fail twice. Otherwise it can hold the
loose step down with its weight. Once its boots have been wet for a
second it can use [current water measurements](../../scenarios/clock/src/stranded/shelter/gauge.rs)
to escape to the next digit. Over equal spans the other step must save
at least a second at boot height without spending longer under water
at visor height. The normal checks on height, headroom, dry landing,
reach and one move per shower still apply. Choosing between steps
before landing still uses completed showers and actual visits.

## The running clock

Start the [05:53:40 visit](spaceling-joinery.md#the-running-clock)
at 16:9 with seed 9715. The clock advances every second. Count ticks
at 60 Hz from the first delivery at tick 9,149. Start heavy rain
at +4,860. Then wait 2,120 ticks after the drain for light rain,
2,600 after the next drain for another downpour and 3,000 after that
for light rain. Each shower and drain takes 3,575 ticks.

| Ticks from delivery | What happens |
| ---: | --- |
| 3,068 | The first brace holds on the 5. |
| 13,651 | The 5 becomes a 6. The pilot takes off. Runoff carries the joined pair almost 4 m sideways. |
| 14,305 | The pilot sets out to search. |
| 14,644 to 14,704 | It opens the seam while standing on the block. |
| 15,064 | The pilot stands on the original step on a new surface. |
| 15,184 | It heads down for the block. |
| 15,356 | The block is in hand. |
| 15,817 to 15,877 | Both joints go back in. The block is now on the right. |
| 16,730 | Heavy rain starts. The pilot is dry upstairs for the entire event. |
| 23,305 | Light rain catches the pilot on the next digit. It flies back to the 6. |

The [running replay](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/running/recovery.rs)
checks both landings. Before the fall the step supports the pilot for
2,936 ticks, including 36 with wet boots. After the rebuild it supports
the pilot for 3,366 ticks, including 66 wet. The two lifts use the
same board identities. The grove still has the same three pieces.

| Same four showers | Dry footing in third (s) | Dry footing in fourth (s) | Wet boots in last two (s) |
| --- | ---: | ---: | ---: |
| Skip the search | 56.05 | 55.17 | 1.20 |
| Recover only the step | 52.85 | 55.23 | 2.08 |
| Rebuild, then release both joints | 59.58 | 54.15 | 0.00 |
| Rebuild and keep both joints | 59.58 | 55.00 | 1.10 |

Rebuilding buys 3.37 seconds of dry footing across these four showers
over skipping the search. The pilot that skips the search gets slightly
more dry footing in the last shower. Returning to the wood can mean a
short spell in water that another route avoids.

## What the second trip buys

Start the [12:32 comparison](spaceling-joinery.md#the-1232-comparison)
with seed 6889. This time retire the **lower** ledge first. After one
heavy shower at +4,860, wait 400 ticks after the drain and change
12:32:50 to 12:33:50. The pilot rebuilds on the rightmost 3. Begin the
next downpour 3,500 ticks after the switch. Wait 1,950 ticks after that
drain for light rain. Three seconds before it starts, change the reading
to 12:43:50 to remove the higher step.

The [matched test](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/salvage.rs)
lets the pilot finish the rebuild in both visits. Just as the second
downpour starts, remove both connections in one replay. The pilot,
terrain and boards have followed identical paths up to that point.
We also tried removing each connection separately, skipping the
search and stopping after the first lift.

| After losing the peg | Wet in second downpour (s) | Wet in light rain (s) | On original step in light rain (s) |
| --- | ---: | ---: | ---: |
| Skip the search | 13.13 | 1.20 | 0 |
| Retrieve only the step | 17.55 | 0.70 | 56.18 |
| Rebuild, then remove the peg | 11.70 | 12.03 | 0 |
| Rebuild, then open the seam | 11.25 | 12.03 | 0 |
| Rebuild, then remove both | 10.53 | 12.03 | 0 |
| Keep both joints | 10.93 | 0.73 | 56.40 |

With either connection missing the step floats away. Keeping them both
saves 11.30 seconds of wet boots in the last shower compared with
removing them both. The pilot that only collects the step can hold it
down with its weight, at the cost of staying there through the flood.
Across the last two showers, the builder spends 6.58 fewer seconds
with wet boots than the pilot that recovers just the step.

This is a benefit of leaving a working step unattended. It varies with
the weather. Change the second downpour to medium rain and the pilot
that loses both joints stays completely dry in the light shower. The
builder still spends 0.73 seconds wet.

### How many times can it use the same timber?

Repeat the lower change 400 ticks after each heavy drain. Give the
pilot the same 3,500 ticks before the next downpour. Only the last
drain leads to light rain. Remove the higher refuge three seconds
before that shower as above.

| Minute readings after 12:32 | Repairs finished | Aboard in light rain (s) | Wet boots in light rain (s) |
| --- | ---: | ---: | ---: |
| 33 → 34 → 44 | 1 | 0 | 13.18 |
| 33 → 35 → 45 | 2 | 55.50 | 0.68 |
| 33 → 35 → 36 → 46 | 3 | 56.97 | 0.58 |
| 33 → 35 → 36 → 38 → 48 | 4 | 56.32 | 0.43 |
| 33 → 35 → 36 → 38 → 39 → 49 | 4 | 53.22 | 0 |

The test checks the identities, dimensions and masses of all three
boards at each rebuild. The 4 has no matching lower bar. Substituting
6, 8 or 9 for 5 in the second row also worked. The rows describe
different landscapes. The matched releases above isolate the joints.

On the fourth repair the soil around an evergreen blocks the usual
landing. The pilot checks the space to take off, clear the bank and
swing the load onto the ledge. It can rise before crossing the bank.
It picks up the short block from the right and fits it on the left,
reversing the first three repairs. Starting from that fourth rebuild,
releasing both joints at the next downpour costs 11.95 more seconds
with wet boots in light rain. Just as on the 3, a second trip lets
the pilot leave the new step unattended.

On the fifth fall both pieces land on the soil itself, half a metre
above the floor. The pilot boards the block, opens the seam and
lifts the step. It lands on its narrow end. There is no safe place
to land with the block. The pilot holds the loose board down with
its weight for the entire downpour. Runoff sweeps the empty upper
step out of the room. Both pieces from the fallen pair survive.
The pilot leaves and returns to the upright step for light rain.
This counts as a fifth delivery and four completed repairs.

We replayed the fifth fall with the search turned off just for that
fall. Then we repeated both visits on a different digit. The four
earlier repairs and the timing of the rain stayed the same.

| Fifth fall and final change | Search | Wet in downpour (s) | Wet in light rain (s) | Aboard in light rain (s) |
| --- | --- | ---: | ---: | ---: |
| 12:39 → 12:49 | Skip | 14.83 | 11.28 | 0 |
| 12:39 → 12:49 | Recover the step | 10.98 | 0 | 53.22 |
| 12:33 → 12:43 | Skip | 11.77 | 0 | 0 |
| 12:33 → 12:43 | Recover the step | 16.92 | 0 | 0 |

Recovering the step saves 15.13 seconds of wet boots on the 9 and
costs 5.15 seconds on the 3. In both cases the step on end survived
under the pilot. On the 3 the pilot found other cover for light rain.

## Interrupted work

In the running visit we varied the start of the third storm. For each
of 15 intervals from starting the search to heading back upstairs,
start rain one tick in, 55 percent of the way through or two ticks
before the next action. We ran all 45 with light rain and again with
heavy rain.
All 90 pilots reached the drain's end. The most time with wet boots
during that event was 1.07 seconds in heavy rain. Every pilot in
light rain kept its boots dry. The work can still be lost. Releasing a
grip in flight can leave the step or block on the floor.

In another run, start heavy rain at +6,777 and leave 4,434 ticks
between events. Use heavy, heavy, light, heavy and light rain. The
second downpour catches the pilot on a loose step, a second before
it would go back for the block. Holding down the new step until the
water rose cost 210 wet ticks in that shower and 941 in the fourth.
Going back to guard the proven higher step cut those to 0 and 30.

### When the better step changes

In the running visit, start heavy rain at +5,711. Start light rain
5,579 ticks after the drain, 52 ticks into the descent for the block.
The pilot cuts the trip short. Its higher step flooded in the first
storm, so it holds the loose step down through light rain.

Wait 6,241 ticks after the drain and start medium rain. The pilot
returns to the loose step. This time the water rises there. The
[escape test](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/running/recovery.rs)
checks that the pilot starts the crossing on the 60th wet tick while
the completed storms still give no reason to prefer the higher step.

| Same medium shower | Time with wet boots (s) | Dry footing (s) |
| --- | ---: | ---: |
| Wait for prior readings before measuring a new step | 14.23 | 42.45 |
| Measure immediately, compare only completed storms | 6.07 | 45.97 |
| Also compare live readings to escape | 1.00 | 51.03 |

We repeated the comparison between the last two rows with light
rain at 0, 25, 52, 84, 115, 145, 173, 206 and 230 ticks after
starting back for the block. Medium rain still started at +24,681.
The live check saved 304 to 341 wet ticks in eight of nine visits.
At 25 ticks both pilots flew straight to the higher shelter.
In another replay with 5,910 ticks between storms, both pilots left
after one second of wet boots. At that timing the earlier rain
already gave them a reason to leave.

### A landing that disappears in flight

The upper step can float away while the pilot is climbing to it.
After a recharge stop on a covered cell, budget for a return flight
as well if both legs fit in the pack. Apply this only to climbs
higher than the usual 0.65 m clearance. Waiting longer on a level
crossing can cost dry time.

Start the fixed visit with light rain at +7,346. Leave 5,859 ticks
between showers. Change 12:32:50 to 12:33:50 exactly 1,964 ticks
before the second shower. Use light, light, heavy, light and medium
rain. In the downpour the pilot flies 44 m across the clock. It
lands under cover with a quarter of a charge. At rain tick 444 its
destination floats loose.

* Leaving with 47 percent sends the pilot into the rescue beam.
* Waiting 68 more ticks gives it 75 percent. It can turn toward
  the rebuilt step and land on the next cell over. It spends
  14.52 seconds wet in the downpour. The repaired step supports
  it for 55.25 and 56.10 seconds in the last two showers.

We varied the gap across 5,835, 5,847, 5,859, 5,869, 5,883 and
5,907 ticks. Six pilots finished all five showers with the reserve.
With only that check turned off, two finished. The two that already
finished saw the same support and water times. These are nearby
timings of one difficult flight.

### When the pilot already has the charge

A stop can itself cost the pilot its shelter. If rain interrupts
the return trip for the block on the floor, compare the recovered
step with the proven refuge. The pilot can fly straight home if it
has the charge to launch immediately and the first cell on the way
out is clear. It still checks the landing, steers around obstacles
and follows the timber in flight. With less fuel, or on a longer
crossing, it can still [stop to recharge](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/running/recovery.rs).

Use the fixed visit with light rain at +6,430, then heavy, medium,
heavy and heavy rain. Leave 5,745 ticks between showers. Change the
reading to 12:33:50 exactly 989 ticks before the second shower.
The pilot has replaced the lower step and is on the floor walking
toward the block when the rain starts. Both pilots have 84 percent
charge, more than the 64 percent needed for the direct flight.

| Ticks into the downpour | Stop on the lower step | Fly straight to the upper step |
| ---: | --- | --- |
| 185 | Land on the loose lower step | Still climbing |
| 199 | Launch again | Still climbing |
| 266 | Approach the upper step | Land on it |
| 318 | Upper step starts to move | Hold it down |
| 332 | First contact with the wood | Still aboard |
| 338 | Lose contact | Still aboard |
| 3,575 | Both steps gone | Upper step still supported |

The direct flight saves 631 wet ticks (10.52 seconds) in that
downpour. The upper step still holds after the fifth shower.
Over the whole visit the pilot gets 39.32 more seconds of dry
footing and spends 42.10 fewer seconds with wet boots.

Over 120 forced changes used in development this choice changed
six visits. Four gained dry time and two lost it. The largest
loss was 2.28 seconds. The three gains of over 29 seconds all
came in visits where a downpour interrupted the trip for the
block. The pilot has to make that choice before seeing how high
the water will rise.

### One pull after the drain

Sometimes the block makes it to the right shelf just as the rain
starts. After the drain, the pilot can go back to finish the job.
It keeps that option for one 75-second watch from the interruption,
including the rain and drain. It checks for a dry landing over the
step and aims for the middle of the shorter block.

The shared [joinery check](../../crates/engine-rapier/src/spaceling/joinery.rs)
needs two free boards resting flat on the same surface. It suggests
a stance for a gap over 1 cm and at most 10 cm. The pilot keeps at
least 5 cm to the edge of the block and reaches up to 7 cm past the
resting hand. The [alignment](../../scenarios/clock/src/stranded/scavenging/step/brace/alignment.rs)
uses ordinary walking controls, a one-tick grip on the step and a release.
Holding on would lift the step off the shelf. The pilot steps back
toward the middle of the block. Both faces have to come within the
original centimeter and pass the full second of fitting again.
A [shower during the pull](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/running/alignment.rs)
opens the hand and ends the attempt.

This lets a pilot guard a loose upper step while the peg holds the
lower one. When choosing between reachable steps, the pilot gives
the loose one another chance after a single wet shower if the lower
one is fastened and still untested. A second failure ends that
preference. The pilot can still lose dry time getting there.

In the [fixed visit](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/salvage.rs)
start medium rain 3,524 ticks after first delivery. Leave 4,000 ticks
after every drain. Follow with light, medium, heavy and light rain.
Change 12:32:50 to 12:33:50 exactly 1,635 ticks before the first
light shower. Change to 12:43:50 three seconds before the last.

The first light shower interrupts the fitting with six ticks to go.
The two boards settle 7.6 cm apart. The hand closes at +15,075.
The step rises about 3 cm and travels 7.5 cm toward the block.
Fitting restarts at +15,110. At +15,170 both joints hold.

| After the interruption | Wet in medium (s) | Wet in heavy (s) | Wet in last light (s) | Wet over five (s) |
| --- | ---: | ---: | ---: | ---: |
| Leave the gap | 4.23 | 10.17 | 13.13 | 34.08 |
| Repair, release before medium rain | 4.23 | 10.17 | 8.48 | 29.43 |
| Repair, release before heavy rain | 5.53 | 16.57 | 0 | 28.65 |
| Repair, leave the upper step unguarded | 5.53 | 22.32 | 0 | 34.40 |
| Repair and guard the upper step | 5.53 | 12.62 | 0.22 | 24.92 |

With both steps intact the pilot gets 56.35 seconds on the original
timber in the last shower. Releasing the joints before medium rain
costs 8.27 more seconds with wet boots in that shower. Releasing
them one shower later changes where the pilot stands during the
downpour. Its weight holds the lower step down, the upper step
washes away, and it finds other cover for the last shower.

The staged removal of the upper ledge matters. Leave the reading at
12:33:50 and end with another downpour instead. The pilot that
finishes the repair spends 3.12 **more** seconds with wet boots
over the five showers than the pilot that leaves the gap.

### A second fall after the pull

Keep the first four showers of the interrupted repair. This time
change 12:33:50 to 12:35:50 at +30,324, 500 ticks after the fourth
drain. The new peg goes with the old surface. The pilot spots the
pair on the floor 69 cm to the right of its landing mark. The block
is on the right, so that is where the pilot has to stand to open
the joint.

The original mark is behind the load. The pilot checks the space
from the block out past the left edge and back over the ledge.
It can climb out holding the step, land, then fly the block up
the right side. Both joints hold at +32,092. Start another downpour
at +33,824. Wait 1,950 ticks after the drain for light rain. Change
to 12:45:50 three seconds before that last shower.

| After the second fall | On step in heavy rain (s) | Wet in heavy rain (s) | On step in light rain (s) | Wet in light rain (s) |
| --- | ---: | ---: | ---: | ---: |
| Skip this search | 0 | 22.35 | 0 | 11.88 |
| Find the pair, reject the route back | 0 | 15.63 | 0 | 6.82 |
| Carry up just the step | 59.58 | 20.00 | 56.60 | 0.62 |
| Rebuild, release both joints before the downpour | 0 | 14.78 | 0 | 11.88 |
| Rebuild, divert on impact | 0 | 14.78 | 0.12 | 6.82 |
| Rebuild, stay on the step | 0 | 14.78 | 55.17 | 0.62 |

The last two pilots follow the same path through first contact.
The landing flexes the fastened boards. The surface under the boots
moves at 0.91 m/s, over the usual 0.12 m/s approach limit. Applying
that limit on impact makes the pilot fly away seven ticks later.

The [landing check](../../scenarios/clock/src/stranded/scavenging/step.rs)
keeps the target while both joints hold and that exact step bears
the boots at the intended landing. A wet or tilted step, missing
support or broken joint can still spoil the landing. The suit has to
balance and meet the same arrival criteria before the flight ends.

Repeat the last two changes with 36 → 46, 38 → 48 and 39 → 49.
In all three cases the pilot that diverts spends one tick on the
step. The other spends 55.18 seconds aboard and 0.62 seconds wet.
The approach can still cost time in water. On the 6, taking the
route back costs 2.57 more seconds with wet boots in the downpour,
then saves 10.17 seconds with wet boots in light rain.
These are different digits on the same clock with the same weather.

The [regression test](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/salvage.rs)
runs the second fall on the 5 one hundred ticks earlier. It keeps
the same waits from the change to heavy rain and from the drain
to light rain. The pilot gets 56.47 seconds on the step.

The landing check also matters before the first fall. Hold the
clock at 12:32:50 with seed 6889. Wait 2,911 ticks for light rain,
then leave 2,058 ticks between showers. Follow with heavy, light,
medium and light rain. The original brace flexes at 0.35 m/s on
contact in the last shower. With only the landing check disabled,
the pilot leaves the step after three ticks and spends 3.18 seconds
wet. Staying with the step gives it 56.35 seconds on the board
without wetting its boots and 5.43 more seconds of dry footing.

## How often did the pilot get its step back?

Compare the [original brace](spaceling-joinery.md#what-changed-over-five-showers)
through `71e1f59a` with salvage through `a0253e07`. The earlier
pilot can cut wood, build both refuges and repair loose steps.
It leaves the joined pair on the floor. The new pilot can go back
for it. These comparisons include the changes to flight, runoff
measurement and shelter choice as well as construction.

Each pair starts from the same fight, clock, seed, grove, terrain
and weather. Both pilots can fail to build or leave early. Count
the first brace when the pilot finishes fastening it. Count the
seam as opened when the pilot starts the lift. A delivery requires
the pilot to climb onto that step on the new surface. Count a
completed repair only when it has fitted the old block again.
Check the body under the boots and the load in each event record.
The block underfoot when the hand opens the joint has to match
the first fit. The load at takeoff and the step under the boots
after delivery have to match the original step. Each new fit has
to use the first block, with no further cutting.

| Clock | Visits | Finished before → now | First brace | Opened seam | Step delivered | Refitted both joints |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Running, development | 360 | 360 → 360 | 238 | 43 | 39 | 22 |
| Running, held back | 120 | 120 → 120 | 71 | 17 | 16 | 9 |
| Fixed, unchanged | 120 | 120 → 120 | 80 | 0 | 0 | 0 |
| Fixed, forced change | 120 | 115 → 120 | 120 | 115 | 108 | 24 |
| Forced change, held back | 60 | 60 → 60 | 60 | 56 | 55 | 9 |
| All visits | 780 | 775 → 780 | 569 | 231 | 218 | 64 |

Count every five-shower pair that both pilots finished, including
visits where they never finished the first brace. A gain means
more dry footing over the five showers. The last two columns are
changes in seconds summed across each row. A dry shower has no
water at boot height on a ledge, even during the drain.

| Clock | Complete pairs | Gains | Ties | Losses | Dry showers before → now | Dry footing (s) | Wet boots (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Running, development | 360 | 42 | 263 | 55 | 1189 → 1204 | +39.07 | −59.53 |
| Running, held back | 120 | 18 | 87 | 15 | 399 → 406 | +50.12 | −25.47 |
| Fixed, unchanged | 120 | 2 | 117 | 1 | 182 → 183 | +5.02 | −2.78 |
| Fixed, forced change | 115 | 61 | 2 | 52 | 176 → 182 | +190.00 | −151.68 |
| Forced change, held back | 60 | 32 | 1 | 27 | 95 → 95 | +66.53 | −20.60 |
| All visits | 775 | 155 | 470 | 150 | 2041 → 2070 | +350.73 | −260.07 |

For dry footing, the pilot must be balanced under cover with dry
boots, supported by the ledge or a recognized step. Time in flight
earns nothing. Wet time counts runoff reaching 5 cm up the boots
at the pilot’s perch, including the approach and drain. The two
times need not add up to the length of a shower.

Across the 775 complete pairs, the new pilot gained 0.45 seconds
of dry footing per visit on average. It kept its boots dry throughout
29 more showers. The five earlier pilots that left before the fifth
shower all did so on clocks with a forced change. They contribute to
the completion counts only.

On the running clocks, pilots gained 89.18 seconds of dry footing
and spent 85 seconds less with wet boots. More visits lost dry
time than gained it. The larger gains made up the difference.
In the last 120 running visits, held back from development, 18
gained dry time and 15 lost it. The 60 forced changes held back
had 32 gains and 27 losses. No pilot in either group left early.

The pilot reached the seam 235 times. Four searches ended at
the joint. Of 231 lifts, 218 put the pilot on the original board
again. It headed back for the block 170 times. On the running
clock it finished 31 of 46 return trips. On the fixed clock with
a forced change it finished 33 of 124. From the start of the second
trip the median time before rain was 15.47 seconds on the running
clock and 7.18 seconds on the fixed one.

In 59 visits the pilot fastened both joints before the next shower.
Those trips took a median of 12.20 seconds. Rain interrupted the
other 111. Five pilots came back after light rain and closed the gap.

Of the 106 unfinished repairs, 37 still had a supported step on
record after the next drain. Five of those had lost the block and
another 23 had no shared support. Of the nine pairs left, six were
tilted. The three flat ones had gaps of about 10.3, 14.3 and 26.2 cm.
Even the closest was beyond the 10 cm limit for a single pull.

### Comparing one decision at a time

Replay each eligible visit from the start, changing one choice.
Check the shared event and motion records up to the choice and the
water and support times for all preceding showers. The arrows go
from changing or omitting the action to the full controller.

* **Search** includes every pilot that reached the seam, even if
  interrupted before opening it. The other pilot notices the loss
  but skips the search.
* **Try both** includes actual return trips for the original block.
  A later search for a washed-out step does not count. The other
  pilot stops after delivering the step.
* **Return after rain** includes pilots that start to line up a
  short pull on two pieces that settled flat and close together.
  The other pilot leaves the gap.
* **Keep both** includes only finished repairs followed by another
  shower. Release both connections in the comparison at the start
  of that shower. The pilot and boards start in the same poses.

The table counts only pairs that finished. Check that the original
step is still known and touching its support after the next drain
and after the fifth. Check the upper step separately. Time aboard
can include wet boots. A single tick on the original step in rain
from that decision onward counts as use. The last two columns are
mean changes per visit over five showers.

| Decision | Pairs | Step at next drain | Step at fifth drain | Both steps at fifth drain | Used in rain | Dry footing (s) | Wet boots (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Skip search → search | 232 | 0 → 115 | 0 → 63 | 0 → 56 | 0 → 122 | +2.11 | −1.10 |
| One lift → try both | 170 | 70 → 101 | 2 → 64 | 0 → 57 | 170 → 75 | −0.14 | +0.32 |
| Leave the gap → return | 5 | 1 → 5 | 0 → 5 | 0 → 5 | 0 → 0 | +5.28 | −1.28 |
| Release both joints → keep both | 64 | 30 → 64 | 1 → 64 | 0 → 57 | 2 → 4 | +0.05 | +0.74 |

All 235 pilots that reached the seam finished the visit.
Three of their counterparts that skipped the search left early.
The pilot that made one lift used the loose step in every visit.
Holding it down with its weight can work for that shower.
By the fifth drain just two of those steps remained.
Making the return trip gave the pilot more dry footing in 85 visits
and less in 85. On average it cost 0.14 seconds of dry footing and
added 0.32 seconds with wet boots.

In all 64 finished repairs the step stayed on the ledge through the
fifth drain. Both steps remained in 57. Only four pilots actually
stood on the repaired step in rain after fastening it again. Two
of those visits gave the pilot less than five seconds aboard. The
pilot often finishes work on a spare that it can leave alone.

The five short pulls all preserved both steps, even though those
pilots never stood on the refitted step in rain within five showers.
Four gained dry time elsewhere. The fifth lost 4.48 seconds of dry
footing. Their choice of where to stand also affected what survived
upstairs.

### Another shower after the repair

Of 180 visits with a forced change, 33 pilots finished rebuilding
on the 3. Extend just those visits. Replay each from the start with
a sixth light shower 1,950 ticks after the fifth drain. All four
pilots repeat the first five showers of their respective comparisons.
In three runs, change 12:33:50 to 12:43:50 three seconds before the
extra shower. The two pilots with intact joints match until then.
Of those 33 repairs, 26 still had a second step on the upper digit
at the fifth drain.

The first column of results counts visits with dry, balanced footing
on the original board in the sixth shower. Times are means across
all 33 visits, including zeros. Only the last column includes earlier
showers. The release happens before the first shower after the repair.

| Starting conditions | Used the step with dry boots | Dry on step (s) | All dry footing (s) | Wet boots (s) | Wet over six showers (s) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Rebuild, leave the clock at 12:33 | 7 of 33 | 11.61 | 56.11 | 0.13 | 27.26 |
| One lift, change to 12:43 | 2 of 33 | 3.29 | 48.28 | 7.67 | 37.38 |
| Rebuild, undo both joints, change to 12:43 | 1 of 33 | 1.70 | 47.08 | 8.90 | 34.77 |
| Rebuild, change to 12:43 | 31 of 33 | 51.91 | 55.10 | 0.74 | 27.87 |

Counting all dry footing in that last shower, keeping the joints
beat releasing them in 30 visits, tied in 2 and lost in 1.
Against one lift the split was 28 gains, 0 ties and 5 losses.
Where the pilot used the rebuilt step, it got 53.38 to 56.37
seconds of dry footing on it.

Look just at the 26 repairs with the upper step still supported.
Leave the clock alone and none of the 26 pilots use the rebuilt
step in this shower. Change the digit and 24 use it. The other two
pilots find cover on different digits. The seven pilots that had
already lost the higher step use the lower one either way.

In these 33 visits with a completed repair, making both trips
saved 6.92 seconds of wet boots on average in the last shower
after the change, compared with one lift. Across all six showers
it saved 9.51 seconds per visit. We deliberately took away a good
landing in most of these tests. The five-shower comparison above
also counts the trips the pilot left unfinished.

### Visits and limits

These timings sample two builds. They show what the pilot does when
the opportunity arises. They cannot tell us how often a random
visitor will build a shelter.

* Repeat the [240 schedules](spaceling-joinery.md#what-changed-over-five-showers)
  with 120 readings held at 12:32:50 and 120 running from 05:53:40.
* For three further groups of 120 running visits, seed Python’s
  `random.Random` once per group with `20261219`, `20261221` and
  `20261224`. For each visit, draw `randint(120, 8040)` for the
  wait from first delivery and `randint(900, 5940)` for the gap
  after every drain. Draw five amounts with `choice("LMH")`.
* For three groups of 60 fixed visits, seed with `20261220`,
  `20261222` and `20261225`. Use waits of 3,300 to 8,040 and gaps
  of 2,100 to 5,940, inclusive. After the five amounts, draw
  `randint(900, 2100)` for the time from changing 12:32:50 to
  12:33:50 until the second shower. All waits are in ticks.

We kept the last group of each new series separate while developing
the rules. Repeating similar weather at one site gives correlated
outcomes. The decision tests select different, overlapping
groups. Only compare the two pilots within each group.

We repeated the [survey of 55 builders](spaceling-base.md#how-often-did-the-pilot-find-a-second-site).
Only two fitted a brace before the first downpour. These are the two
starts used above. We also repeated the [earlier weather schedules](spaceling-base.md#matched-visits)
on other clocks and on the 12:58 relocation. Each pair below finished.
The last two columns give the total change in ticks across each row.

| Check | Pairs | Light showers with no wet boots, both versions | Dry footing | Wet boots |
| --- | ---: | ---: | ---: | ---: |
| 12:58 with fixed waits | 9 | 30 of 30 | 0 | 0 |
| 12:58 with varied waits | 72 | 140 of 144 | −2 | 0 |
| Fixed clocks, five showers | 20 | 30 of 40 | −4 | 0 |
| Running clocks, five showers | 18 | 31 of 36 | −1 | 0 |
| Eight clocks, ten showers each | 24 | 57 of 72 | −188 | +186 |

All the extra wet time came from two of the ten-shower visits.
Start at 12:32:50 and wait 4,860 ticks before heavy rain and 1,950
after each drain. In the third downpour the pilot stays with the
original step as it flexes. This saves one flight in both visits.
Wet times match for the first six showers.

Keep the rain heavy through the ninth shower. The pilot spends
127 more ticks wet in the seventh and 56 more in the eighth.
With the mixed sequence HHHLLHHMLL it spends three more ticks
wet in the tenth. H, M and L denote heavy, medium and light rain.
Switching off just the landing check restores the earlier wet
times in both visits. Both pilots spend exactly the same time
on the step in each shower. Their positions differ.
For instance, at the first wet tick of the seventh downpour the
two pilots stand 6 cm apart.

The pilot still needs a low, reachable joint, time for two trips
and a place to land with the block. It cannot straighten an
upright step, predict a digit change or forecast the next shower.

### Running the checks

Run the [shared hand tests](../../crates/engine-rapier/src/spaceling/tests/joinery.rs)
and the Clock visits from the repository root. They build the
situations through play and make assertions on real contacts, grips
and joints. The larger comparisons above come from separate local
replays. The tests need no saved frames or run data.

```sh
export RUST_MIN_STACK=16777216
export RUST_TEST_THREADS=2
cargo test --locked --profile ci -p engine-rapier --lib spaceling::tests::joinery
cargo test --locked --profile ci -p scenario-clock --lib stranded::tests::wood::step::reuse::brace
cargo test --locked --profile ci -p scenario-clock --lib stranded::shelter::gauge
```
