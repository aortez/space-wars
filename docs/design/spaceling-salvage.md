# Rebuilding after a digit change

At six o’clock the 5 disappears. Its wooden step falls with the little
block still attached. After the drain, the pilot finds both pieces,
opens the joint by hand and makes two trips up the 6. The pilot leaves
the rebuilt step unattended through a downpour. In a later light shower
the same piece of timber gives it 55 seconds of dry footing.

A rebuilt step is most useful when the other roof disappears.
Across [1,140 schedules](#how-often-did-the-pilot-get-its-step-back)
the pilot completed 116 repairs. Every repaired step had support
at each later drain, but only eight pilots stood dry on one for a
second during the remaining showers. In a [sixth shower](#what-if-the-upper-refuge-goes-away)
after the change to 12:43, 40 out of 46 pilots used the step dry.
Replaying [432 starts](#including-starts-where-the-pilot-built-nothing)
shows how rarely a pilot gets the chance to build in the first place.

## What survives the fall

A [brace](spaceling-joinery.md) has two connections. The peg goes
with its surface even if the next digit lights the same cell. The
seam between the boards can survive. The pilot forgets the old
footing and its runoff history. It remembers where to look and
the identities of the pieces. Falling rain or water halfway up
the suit on the floor below can erase that lead.

1. **Find the boards.** The [search](../../scenarios/clock/src/stranded/scavenging/salvage.rs)
   starts at the next pause after ordinary repairs. A lost step
   shortens the watch to at most two seconds. If the new digit has
   a matching recess or the pilot knows another site, try once
   within a cell of the old position. The shared [hand](../../crates/engine-rapier/src/spaceling/grip.rs)
   must see the step within 2 m.
2. **Open the seam.** Check the loaded route and allow charge to
   divert. Stand on the block, face the step and reach with a free
   hand for a second. The [fitting checks](../../crates/engine-rapier/src/spaceling/joinery.rs)
   require both boards to rest on the same surface, with no other
   attachments. The floor or a level bank resting on it up to 0.65 m
   high will do. The joint opens at the current poses and velocities.
   Rain on the last tick can interrupt the work.
3. **Lift the step.** Grip the exposed edge, fly up, let go and
   jump onto the board. The pilot can measure runoff at the installed
   height right away. A dry record requires standing there in rain.
4. **Fetch the block.** After two seconds, with a full charge and
   another refuge still supported, check the block and route again.
   Carry the block by a corner, land on the step, walk out and let
   it swing down beside either end. Jump onto it, turn and
   [fit both joints](../../scenarios/clock/src/stranded/scavenging/step/brace.rs).

## Keeping a way out

The [flight controller](../../scenarios/clock/src/stranded/flight.rs)
checks a braking distance ahead, 3.125 m at full airspeed. On a
descent it can brake before crossing the edge of the other step.
For a search through branches it can stop upstairs and approach
from above. On the floor a bank can block a diagonal launch.
The pilot looks for a crossing above it with room to climb first
or to brake before the bank. A loaded takeoff needs space for the
boots and board, with a wider swing at the top.

If rain starts over a dry lip the pilot can finish a delivery. Below
the lip it drops the load and seeks shelter. It can recharge on the
recovered step, allowing for a turn back if the upper board floats
away. If a board rolls during landing, it can finish the same flight
to the ledge and try the step again once it settles.

The pilot can use its weight to hold down a loose step. After one
second with wet boots, [live runoff readings](../../scenarios/clock/src/stranded/shelter/gauge.rs)
can justify moving to the next digit. Over equal spans the other
step must save at least a second at boot height without more time
under water at visor height. The usual checks on headroom, height,
dry landing, reach and one move per shower still apply. Choosing
between steps before landing uses completed showers and visits.

## Replaying with walking recovery

The [shared suit](spacelings.md#walking-jumping-and-jetpack-charge)
recovers energy on the way to the next job. The 05:53:10 visit with
the tanks from `a67bfa12` now delivers the first step at tick 10,775,
16 ticks earlier. The timings and comparisons below record the
earlier pilot. For the current [running tests](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/running/recovery.rs)
count from the new delivery.

| Visit | How to time the rain |
| --- | --- |
| Both trips after six | Start heavy at +4,566, light at +10,691, heavy at +16,866 and light at +23,441. |
| Divert on the floor | Start heavy at +4,876. Start the next shower when the pilot chooses to board the cleat, before takeoff with less than half a charge. |
| Interrupt takeoff | Start heavy at +92 seconds. Start the next shower when the pilot has the step in hand. |
| Close the gap | Start medium at +7,042. After six, start light half a second after release of the cleat on the new ledge. The boards settle 6.25 cm apart. |
| Escape rising water | Start heavy at +100 seconds. Keep the 5,500 and 6,241 tick gaps after the drains. |

In the fixed 12:32:50 visit, start the next downpour 3,485 ticks
after each change in the sequence 33, 35, 36, 38. The same pair must
still come apart, travel in two loads and support the pilot again.

### Which visits changed?

With the tanks from `a67bfa12`, we repeated three running openings
at 16:9 before and after walking recovery. Start light rain 0–360
ticks after Tanks in steps of 30 ticks. Start the tree as soon as
the drain ends, except at 05:53:10 where we wait another five ticks.
Allow 4,000 ticks from Falling. Count a step only when the pilot
has let go and stands balanced on the original wood on its intended
ledge.

| Start | Seed | Successful delays before, in ticks | With walking recovery |
| --- | ---: | --- | --- |
| 03:24:00 | 9556 | 0, 60, 180 | 60, 90, 330 |
| 05:53:10 | 9715 | 60, 90, 120, 210 | 60, 90, 120, 210 |
| 07:28:50 | 9715 | 150, 180 | 150, 180 |

Both pilots built nine steps in 39 starts. At 03:24 the 60-tick
start changed ledges. The 180-tick start lost its step opportunity,
so the [far bank test](../../scenarios/clock/src/stranded/tests/wood/step/reuse.rs)
uses 90 ticks to follow the return and loss of support at 03:30.
At 05:53 the four deliveries finished 8–16 ticks sooner. At 07:28
the first deliveries matched, but the two later falls now start
44 seconds apart to catch both repairs.

We also repeated the [nine fixed 12:58 visits](spaceling-base.md#matched-visits)
on both versions. Each pilot moved its original step in all nine
visits. The first delivery, pickup, second delivery, time wet and
dry time on covered support matched in every pair. All 30 light
showers stayed dry. With the 81-second gap and three downpours first,
wet time fell from 23.90 to 21.12 to 13.35 seconds as before.

## The running clock

Repeat the [05:53:10 opening](spaceling-joinery.md#the-running-clock).
The clock advances every second. Count from first delivery at tick
10,791. A second takes 60 ticks. A shower with its drain takes
3,575. The [running tests](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/running/recovery.rs)
follow the hand, the boards, their supports and both joints.

| Ticks from delivery | What happens |
| ---: | --- |
| 1,783 | After two flights the pilot stands on a second piece high on the 0. |
| 2,975 | It fits the block beside the first step on the 5. |
| 4,550 | Heavy rain. The pilot stays dry upstairs. The peg holds downstairs. |
| 10,675 | Light rain. Of the two steps, only the one on the 5 is within reach. |
| 13,809 | At 06:00 the pilot flies clear as the peg goes with the ledge. |
| 14,250 | The shower drains. The step has drifted 3.66 m along the floor. |
| 14,425 | The pilot sets out to search below the old site. |
| 14,755 to 14,815 | It stands on the block, opens the seam and takes the step. |
| 15,176 | It stands on the same board, now on the 6. |
| 15,296 to 15,446 | It goes back for the block, takes hold and recharges. |
| 15,981 | The block is fastened on the other end of the step. |
| 16,850 | Heavy rain. The pilot shelters on the 0. |
| 23,425 | Light rain. The pilot returns to the step on the 6. |

Before six the step supported the pilot for 49.55 seconds of the
second shower, with 0.60 seconds of wet boots. In the last shower
it stood on that same board for 56.10 seconds, 55.02 of them dry.
Skipping the search gave zero wet ticks in that last shower on a
different route. Here the repair preserved another landing.

## What the second trip buys

Reproduce the [12:32:50 build](spaceling-joinery.md#the-1232-comparison).
Hold the reading fixed. The first delivery, tick 10,199, is zero. At
+2,847 the pilot finishes the original brace. Start heavy rain at
+4,860. Let it drain and wait 400 ticks, then change to 12:33:50.
The pilot starts looking 120 ticks later, takes the step at +9,344,
stands on it at +9,707 and returns for the block. At +10,559 both
joints are back in place.

Start another downpour 3,500 ticks after the digit change. Wait
3,420 ticks after it drains, change to 12:43:50 to remove the upper
shelter, then start light rain 180 ticks later. All six pilots spent
12.78 seconds wet in the first storm. Each row repeats the opening
with the indicated change. Release a connection only after the full
repair, just before the second downpour.

| What the pilot did | Wet in second downpour (s) | Wet in light rain (s) | On original step in light rain (s) |
| --- | ---: | ---: | ---: |
| Rebuilt both joints | 11.12 | 0.73 | 56.13 |
| Skipped the search | 13.13 | 4.38 | 0 |
| Stopped after the first lift | 20.72 | 0.18 | 0 |
| Rebuilt, peg released | 10.93 | 11.80 | 0 |
| Rebuilt, wood joint released | 11.23 | 12.03 | 0 |
| Rebuilt, both released | 10.63 | 11.80 | 0 |

After a single lift the pilot used its weight to hold the board down
for the entire second downpour. It got wetter then and found a dry
route away from the board in the last shower. Removing the joints at
the same moment and pose isolates what kept the step in place.
Skipping work altogether changes where the pilot is when rain starts.

The [fixed clock tests](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/salvage.rs)
also follow the same pieces through changes to minutes 33, 35, 36
and 38. After each flood they have another chance to fall. On the
fourth rebuild a soil bank blocks the usual approach. The pilot
carries the block to the opposite end of the step. A fifth change to
minute 39 puts the pair on a low bank. The pilot can still open the
joint and deliver the step. That last lift provides loose footing.

### Varying the last shower

Wait 45, 50, 60, 65, 81, 90, 108 or 137 seconds from the preceding
drain to the final light rain. On the fixed clock remove the upper
refuge three seconds before that rain. On the running clock leave
the digits alone. In each row compare doing both trips with a
single change. Gains, ties and losses count dry footing in the last
shower only. Time differences are totals for completed pairs.

| Clock | Comparison | Gains | Ties | Losses | Dry footing (s) | Wet boots (s) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 12:32 | Skip search | 8 | 0 | 0 | +46.22 | −42.97 |
| 12:32 | One lift | 4 | 0 | 4 | −6.22 | +2.82 |
| 12:32 | Release both joints | 7 | 0 | 0 | +48.70 | −53.05 |
| 05:53 | Skip search | 1 | 0 | 7 | −4.20 | +2.17 |
| 05:53 | One lift | 4 | 0 | 4 | +22.23 | +1.58 |
| 05:53 | Release both joints | 6 | 0 | 2 | +30.42 | −0.75 |

The pilot used the rebuilt board for at least a second in all eight
fixed visits and in two running visits. In the 108-second fixed
comparison the pilot with both joints released left before the end
of the light shower. The other seven pairs supply that row.

## Interrupted work

The [running tests](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/running/recovery.rs)
vary the first storm after delivery and the gap after each drain.

- **Finish a landing.** Start medium rain at +7,210. After six, bring
  rain when the loaded pilot clears the lip within one suit radius of
  the landing. It delivers the step and gets over 50 dry seconds
  upstairs. The downpour leaves its boots dry. Medium rain costs
  72 wet ticks. Rain at takeoff in the +5,510 heavy visit costs the
  delivery.
- **Close a gap.** Start medium rain at +6,797 and light rain 84
  seconds after the drain. The boards settle about 6 cm apart.
  [After the drain](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/running/alignment.rs)
  the pilot stands on the block, pulls the step for one tick, lets
  go and checks the fit again. The shared hand measures the stance
  across local gravity on a moving surface too. Rain ends the attempt.
- **Escape rising water.** Start heavy rain at +5,960, then light
  and medium rain with gaps of 5,500 and 6,241 ticks. The pilot
  holds the loose step down. After a second with wet boots in the
  last shower the current readings outweigh its earlier experience.
  It gets more than 47 dry seconds upstairs.

For the [fixed tests](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/salvage.rs),
hold 12:32:50, start light rain at +6,430, then wait 4,756 ticks
after the drain and change to 12:33:50. Vary the time to heavy rain.

| Ticks from change | Route and cost |
| ---: | --- |
| 1,363 | Too little charge. Land on the lower step first. |
| 1,380 | A clear ascent. Flying directly to the upper step cuts wet time from 19.65 s with a forced stop to 11.77 s. |
| 1,420 | A shelf blocks a vertical climb. A bank lies within braking distance. The pilot stops first. In a trial with the check disabled it also made the direct flight. |
| 1,435 | The pilot has walked far enough to turn under the shelf. It saves the upper step, cutting wet time from 16.42 s with a vertical path requirement to 11.77 s. |

Delays of 1,437, 1,440 and 1,455 ticks gave the same result as 1,435.

For a moving target start light rain at +7,346. Change to 12:33:50
3,895 ticks after the drain. Bring light rain after 2,605 ticks and
heavy rain 259 seconds after the second drain. The pilot recharges
on the way up and diverts back to the brace when the upper step
moves. Budgeting only for the outward leg raises wet time from
17.20 to 19.62 seconds, though the pilot gains 1.50 seconds of
dry footing.

### Two interrupted landings

A digit can change when the pilot is already braking over the
landing. The pilot first looks for a safe diversion. With none in
reach it checks for a dry, clear block in the same place under both
boots. It can finish the flight on that new surface. Charge, thrust
and the flight deadline carry on as before. A peg, the old shelter
and its runoff history still disappear.

On the running clock at 05:53:10, wait 3,071 ticks from delivery
and 4,661 after each drain. Use light, light, heavy, light and light
rain. At 06:06 the 5 becomes a 6 with the pilot 22 cm above the top.
With 13% charge left the pilot cannot afford another flight. When it
tried to hover, its landing reserve triggered a rescue. It now
[finishes the descent](../../scenarios/clock/src/stranded/tests/jetpack.rs)
in seven ticks and recharges. It still gets 10.75 seconds of wet
boots in the last shower. Skipping the search gave the pilot the
same dry route as in the version before salvage.

At 12:32:50 start light rain at +7,904, let it drain, then change to
12:33:50 after 3,463 ticks. The pilot dives toward the floor and lands
on the [solid ledge beside the spare board](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace.rs).
When the flight times out the boots have already had support there
for 9.63 seconds. The pilot can settle there and continue its visit.
Start medium rain 1,314 ticks after the change. Follow it with heavy,
medium and light rain, waiting 4,777 ticks after each drain. The
pilot gets the original step loose, loses it to the second shower
and keeps the upper refuge through the fifth drain.

## How often did the pilot get its step back?

The [brace version from #1087](spaceling-joinery.md#what-changed-over-five-showers)
can build both refuges and repair a loose step. It leaves joined
boards on the floor. The comparison includes the new search, the
extra trip, the flight changes and the use of live water readings.
We replayed both versions after [physical tank rounds](https://github.com/aortez/space-wars/pull/1083)
changed the opening fight.

Each pair starts from the same clock, seed, fight, trees, terrain and
weather. The initial delivery has to match. Count a brace after both
joints are in place. Count an opened seam when the pilot actually
takes the original step. A delivery requires the pilot to climb
onto that board on the new surface. A full repair requires both
fittings with the same block. Check the body under the boots, the
object in the hand and the absence of further cutting at each repair.

| Clock | Visits | Finished before → now | First brace | Opened seam | Step delivered | Refitted both joints |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Running | 480 | 480 → 480 | 313 | 64 | 61 | 31 |
| Fixed | 120 | 120 → 120 | 80 | 0 | 0 | 0 |
| One digit change | 180 | 175 → 180 | 180 | 170 | 169 | 46 |
| All repeats | 780 | 775 → 780 | 573 | 234 | 230 | 77 |
| Fresh, running | 240 | 239 → 240 | 154 | 36 | 30 | 14 |
| Fresh, digit change | 120 | 117 → 120 | 120 | 110 | 108 | 25 |
| All fresh | 360 | 356 → 360 | 274 | 146 | 138 | 39 |

Count every pair both pilots finished, including visits without a
brace. A gain means more balanced time with dry boots under a roof
on a ledge or recognized step. Flight earns nothing. Wet time counts
runoff at 5 cm on the boots at the pilot's perch through approach
and drain. A dry shower has zero such ticks. The last two columns
are totals across pairs. Time in the air can reduce both numbers.

| Clock | Complete pairs | Gains | Ties | Losses | Dry showers before → now | Dry footing (s) | Wet boots (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Running | 480 | 56 | 342 | 82 | 1,633 → 1,649 | +10.20 | −55.08 |
| Fixed | 120 | 2 | 116 | 2 | 185 → 185 | −17.08 | +13.40 |
| One digit change | 175 | 84 | 8 | 83 | 272 → 271 | +22.63 | −0.98 |
| All repeats | 775 | 142 | 466 | 167 | 2,090 → 2,105 | +15.75 | −42.67 |
| Fresh, running | 239 | 32 | 163 | 44 | 794 → 790 | +6.03 | −33.88 |
| Fresh, digit change | 117 | 62 | 7 | 48 | 158 → 162 | +18.57 | −0.48 |
| All fresh | 356 | 94 | 170 | 92 | 952 → 952 | +24.60 | −34.37 |

Every pilot in the new version finished all five showers. Nine
earlier pilots left by rescue beam. On all 1,140 schedules the two
pilots matched on the first delivery, first brace if present,
supported boards at the first drain, first-shower wet time, dry
footing and time on the original board.

Across the 1,131 complete pairs the new version gained a total
of 40.35 seconds of dry footing. More visits lost dry time than
gained it, 259 to 236. The two [additional sets](#how-to-repeat-the-weather-schedules)
even differed in direction. The first lost 55.73 seconds across
178 complete pairs. The last set, picked after the flight changes,
gained 80.33 seconds across 178 pairs. Neither change amounts to
half a second per visit.

The effect on the structure was easier to see. **All 116 rebuilt
steps** had support at every later drain, 433 checks in all.
At the fifth drain 107 pilots had both steps. Just eight pilots
got a dry second on the repaired step during a later shower. Six
of those eight no longer had the other step at the fifth drain.

Two running visits show why a change in dry time needs the movement
record. In both, the clock starts at 05:53:10.

- Wait 7,330 ticks after delivery and 5,529 after each drain. Use
  heavy, medium, medium, heavy and heavy rain. The pilot repaired
  both joints at +15,576 and gained 39.42 seconds of dry footing
  over #1087. It never stood on the original board during a shower.
  It finished every shower at the same upper landing. The earlier
  pilot finished showers three and four on different digits.
- Wait 7,421 ticks and use gaps of 3,143. Alternate light and heavy
  rain, starting with light. The pilot set out at +13,967. The
  downpour caught it 172 ticks later. It turned back and spent
  23.42 seconds wet that shower. Skipping the search with the same
  controller cost just 1.20 seconds wet and gave 32.25 more seconds
  of dry footing across the five showers.

### Comparing one decision at a time

For each decision in the 780 repeats, replay from the start. Match
the movement and work records up to the decision and the wet,
dry and support times in every preceding shower. The groups
overlap. Read each row separately.

- **Search.** Include every trip to find the fallen pair, even when
  rain caught the pilot on the way down. The comparison pilot
  notices the loss and skips that search. Other repairs can still
  go ahead.
- **Go back for the block.** Include every return trip for that
  particular block. The other pilot stops after delivering the
  step. Both can still respond to storms.
- **Try a pull.** When the pilot starts lining up on two loose
  boards after rain, leave the gap in the comparison.
- **Keep both joints.** After a full repair, release both joints
  in the comparison just before the next shower. The pilot and
  boards have the same poses and velocities at that instant.

Count completed pairs with at least one shower after the decision.
The arrows go from the comparison to the full controller. A kept
step must still be known and in contact with its support. Count use
as at least a second standing on the original board during rain or
drain from the decision onward, including time with wet boots. The
last two columns give the mean change per visit over five showers.

| Decision | Pairs | Step at next drain | Step at fifth drain | Both steps at fifth drain | Used the step | Dry footing (s) | Wet boots (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |

| Search | 299 | 0 → 132 | 0 → 79 | 0 → 74 | 0 → 21 | +0.48 | −0.50 |
| Go back for the block | 187 | 75 → 116 | 2 → 78 | 0 → 74 | 43 → 15 | −0.17 | −0.19 |
| Try a pull | 3 | 2 → 3 | 0 → 3 | 0 → 3 | 0 → 0 | −0.73 | +0.79 |
| Keep both joints | 77 | 33 → 77 | 0 → 77 | 0 → 74 | 0 → 2 | −0.27 | +0.50 |

Of the 299 searches, 237 reached the seam. Those visits gained
1.42 seconds of dry footing per trip. The other 62 lost 3.12 seconds
per trip. The pilot has to decide whether to leave before it knows
which kind of trip it will get.

The additional schedules included 185 searches. Those pilots lost
0.26 seconds of dry footing and spent 0.17 seconds longer wet per
trip compared with skipping the search. Across both sets, 240 of
484 searches gained dry time, 243 lost and one tied. The 101 trips
that ended before work on the seam cost an average of 2.52 seconds
of dry footing. This split describes how the trips turned out.
It does not tell the pilot when the next storm will start.

Going back for the block preserved far more steps. Stopping after
one trip could mean spending a whole shower on the loose board,
holding it down with the pilot's weight. That helps explain the
drop in use from 43 to 15. The pilot could leave a fastened step
alone. The three pulls closed small gaps, but the pilot never
stood on those repaired boards for a second during the later rain.

### What if the upper refuge goes away?

Take the visits with a forced change to 12:33:50 where the pilot
repaired both joints before another shower. Replay those visits
four ways. In each case check that the first five showers match
the corresponding five-shower run. Add a light shower 1,950 ticks
after the fifth drain. Leave one clock alone. In the other three
change 12:33:50 to 12:43:50 three seconds before the sixth shower.
The digit change removes the upper landing if it is still there
and can also redirect runoff. In the release comparison, take both
joints out just before the first shower following the repair.

Count at least one second dry and balanced on the original step
in the sixth shower. Times are means including zeros. Only the
last column includes earlier showers.

| Action and final reading | Used the step dry | Dry on step (s) | All dry footing (s) | Wet boots (s) | Wet over six showers (s) |
| --- | ---: | ---: | ---: | ---: | ---: |

| Rebuild, stay at 12:33 | 4 | 4.84 | 56.33 | 0.06 | 30.28 |
| One lift, change to 12:43 | 2 | 2.43 | 47.91 | 8.61 | 42.95 |
| Rebuild, release both, change to 12:43 | 0 | 0.00 | 47.36 | 9.08 | 38.48 |
| Rebuild, change to 12:43 | 40 | 48.25 | 55.24 | 0.93 | 31.15 |

All 46 pilots finished all four replays. The pilot had both steps
at the fifth drain in 43 of them. With the clock left alone, just
one of those 43 used the original board dry. After the change to
12:43, 37 did. The other three visits had already lost their upper
step and used the repaired board either way.

With the same change to 12:43, keeping both joints improved dry time
over releasing them in 41 visits. Four tied and one lost. Compared
with doing just one lift, 36 gained, two tied and eight lost.
On average, the pilots spent the least time wet when they could
keep both roofs.

### Removing the upper refuge in every visit

The comparison above starts with pilots who finished the repair.
For a separate check, take **all** 120 additional schedules with
a forced change to 12:33, including the pilots who never made a
brace. Add the same change to 12:43 and light shower after the
fifth drain. Compare the pilot from #1087 with the new one.
Check that adding the sixth shower leaves the first five unchanged
for each pilot.

Each row counts completed pairs. As before, count at least one
dry second on the original board. The two middle times cover the
sixth shower only. The final column measures the cost across the
whole visit. All times are means in seconds.

| Visits | Pairs | Dry on step | Dry footing | Wet boots | Wet over six showers |
| --- | ---: | ---: | ---: | ---: | ---: |
| All | 115 | 0 → 23 | 47.27 → 49.53 | 8.83 → 6.74 | 43.46 → 41.51 |
| Refitted | 25 | 0 → 23 | 46.66 → 55.50 | 9.77 → 0.52 | 38.21 → 29.34 |
| Other | 90 | 0 → 0 | 47.43 → 47.87 | 8.56 → 8.47 | 44.92 → 44.89 |

The new pilot finished all 120 visits. The earlier one finished 115.
Of those pairs, the new pilot gained dry time in the sixth shower
in 64, tied in 16 and lost in 35. Most of the difference in wet time
came from the 25 visits with a full repair. The two groups
differ in weather and in how much time the pilot had to work.
Only the comparison that [releases the joints](#what-if-the-upper-refuge-goes-away)
holds the trip itself fixed.

The result also appeared in the last group of 60 schedules.
Across 58 complete pairs the new pilot spent 7.25 seconds wet in
the last shower, down from 8.34. Ten pilots used the original
board dry.

## Earlier shelters

At [12:58](spaceling-base.md#the-1258-visit), repeat the [nine schedules](spaceling-base.md#matched-visits)
and the 72 with varied waits. Compare the brace version with this
one. All 30 light showers in the first group stayed dry. The nine
visits matched on dry footing and wet time. Among the other 72,
71 tied on dry footing and one gained 45 ticks. In that visit the
first downpour cost 46 fewer wet ticks. For that case wait 4,739
ticks after delivery and 3,200 after each drain. Use three heavy
showers and two light ones.

Repeat the [earlier two-site visits](spaceling-base.md#how-often-did-the-pilot-find-a-second-site),
starting the running clock at 05:53:00. All 30 single showers
matched on dry footing and wet time. In the 120 five-shower visits
one gained dry footing, one lost and 118 tied. Both versions kept
dry boots in 261 of 600 showers. Across those 120 visits the new
pilot gained 77 dry ticks and spent 84 more ticks wet. The visit
with the largest gain also accounted for 81 of the extra wet ticks.
At 12:32:50 wait 3,129 ticks after delivery, then 5,890 after each
drain. Use heavy, medium, light, light and medium rain. The
difference in wet time comes in the last shower.

### Getting to the first step

We also replayed the [55 openings that originally produced a step](spaceling-base.md#how-often-did-the-pilot-find-a-second-site).
Keep the original seeds and readings, including the one 4:3 visit.
Wait 180 ticks after Tanks, start light rain, grow the tree as soon
as the drain ends, then allow 4,000 ticks from the start of Falling
for a delivery.

Immediately [before the new tank rounds](https://github.com/aortez/space-wars/commit/9cad1bf0453871e93c4f7b9c3cd73fd1929ef181)
all 55 produced the same step on the same cell at the same tick as
in the original survey. After [the change](https://github.com/aortez/space-wars/pull/1083)
all 55 pilots still survived Tanks, the light shower and tree growth.
Only **nine** delivered a step. We checked the same starts on
[main before the shelter changes](https://github.com/aortez/space-wars/pull/1085)
and with the whole series. The first deliveries and the outcomes of
the other 46 visits matched between those two versions.

- Eleven pilots died, six left when they ran out of landings and
  two went out of bounds.
- Twelve delivered wood on the floor and seven tried a floor haul
  and gave up. Five found no route and two found no settled wood.
  The last pilot, starting at 05:53:40, tried a ledge delivery and
  abandoned it.

Check the nine builders again 81 seconds after delivery. One had a
second step. None had completed a brace. These openings were selected
under the earlier physics. Even the nine deliveries changed in at least
one of the three details checked above.

### Ten showers in a row

Take those nine builders and add the three openings used here at
05:53:10, 12:32:50 and 12:58:50. For each opening play three
sequences, `HHHLLHHMLL`, `HHHHHHHHHL` and `MMHHLLMMLL`, with H,
M and L for heavy, medium and light. Wait 4,860 ticks from
delivery, then 1,950 after each drain. Let the five running
clocks from the survey and the 05:53:10 clock advance. Hold the
other six readings fixed.

All 36 pairs finished. Nobody opened a seam. Wet time matched in
all 360 showers. Dry footing matched in 358. It fell by a tick in
the tenth shower of the second sequence at 12:54:30 with seed 9715
and rose by a tick in the eighth shower of the third sequence at
12:32:50.

The pilot with the second step in the survey started at 03:28:50
with seed 9715. It got the short block up to the first step and
gave up after three seconds waiting for it to settle. In the first
sequence the original step washed away. The upper step lasted all
ten showers and the pilot never got its boots wet.

### Including starts where the pilot built nothing

Repeat the [original Clock survey](spaceling-scavenging.md#does-the-step-help)
with seed 9715. Hold the reading fixed at second 50 for minutes 05,
10, 18, 28, 44 and 58 of each hour on 4:3, 5:3 and 16:9 displays.
Use the same opening as the survey above and count the first
delivered step within 4,000 ticks from the start of Falling.
Each version gets all 432 starts, including ones with no pilot.

| Version | Pilots after Tanks | Steps delivered |
| --- | ---: | ---: |
| Before physical rounds | 423 | 5 |
| After physical rounds, before the shelter changes | 428 | 6 |
| After the shelter changes | 428 | 6 |

Only 03:28:50 at 16:9 produced a step with both kinds of round.
After the change the other five deliveries came at 00:28:50, 06:28:50
and 07:28:50 at 16:9 and at 12:58:50 and 13:58:50 at 4:3. The
shelter changes kept all six delivery ticks, boards and cells.
This one seed shows how much the openings moved. It gives little
evidence of a change in how often a pilot builds.

One other result changed during the shelter work. At 09:05:50 on
the 4:3 display the pilot changed course during the dive after
Falling, got up and survived the observation period. Before the
shelter work it died. The pilot in #1087 and the new pilot followed
the same route. Neither built a step.

Repeat the three [ten-shower sequences](#ten-showers-in-a-row) with
the six builders. The 03:28:50 visit also appears in the earlier
survey. Allow for the [drain time on each display](../../scenarios/clock/src/rain.rs).
A shower takes 3,924 ticks at 4:3 and 3,575 at 16:9. All 18 pairs
finished. None built a brace. Only 06:28:50 differed from #1087.
The pilot had two more wet ticks in shower eight of the first
sequence and two fewer dry ticks in shower seven of the second.

## How to repeat the weather schedules

The 1,140 schedules in the five-shower comparisons sample two openings.
They share terrain and timber within each opening. The frequencies
describe those visits. They cannot predict how often an incidental
pilot will build in ordinary play.

- Repeat the [240 schedules](spaceling-joinery.md#what-changed-over-five-showers)
  with 120 readings held at 12:32:50 and 120 running from 05:53:10.
- For three more groups of 120 running visits, seed Python's
  `random.Random` with `20261219`, `20261221` and `20261224`.
  For each visit draw `randint(120, 8040)` for the wait after first
  delivery, then `randint(900, 5940)` for the gap to repeat after
  each drain. Draw five amounts with `choice("LMH")` for light,
  medium and heavy. All waits are in ticks.
- For three groups of 60 fixed visits, seed with `20261220`,
  `20261222` and `20261225`. Draw the wait from 3,300 to 8,040
  and the gap from 2,100 to 5,940 inclusive. After the five amounts, draw
  `randint(900, 2100)` for the time from changing 12:32:50 to
  12:33:50 until the second shower.

The last group of each series was held back in the original work.
All 780 schedules are repeat checks now. The openings changed with
the tank physics. Within an opening we kept all timings after first
delivery, including those that interrupted a job.

Repeat those draws in two further groups. Each has 120 running
clocks and 60 with one forced digit change. Use seeds `1082001` and
`1082002` for the first group, then `1082011` and `1082012` for the
second. We picked the first group after adjusting the turn under
the shelf. We fixed the second group after the two landing changes,
before seeing any of its outcomes. All 1,140 schedules are distinct.

## A test for a first workshop

In the 55 survey openings no metal wreck pieces remained when the
tanks began to withdraw. Twenty-one pilots had left an escape pod.
The other 34 were thrown clear. Five of the twelve pilots who later
delivered wood on the floor were within a meter of their empty pod
at withdrawal.

The [collision groups in Tanks](../../scenarios/clock/src/events/tanks/wreck.rs)
let pilots climb out without colliding with the shell. They also
filter it out of the shared hand's sight and reach queries. We ran
both queries each tick with the pilot's own pod as the candidate.
During the fight none of the 21 pilots could see it through
`visible_material`. All 21 could once the [hills started moving](../../scenarios/clock/src/events/tanks.rs).
By then the scene was carrying the pod away. Checking both facing
directions, `grip_target` found a point in 17 visits. No pilot had
support underfoot at the same time. The last target vanished within
ten ticks. We never closed the hand.

At 16:9 from 03:52:25 with seed 6889 and the survey waits, the
[pod](../../scenarios/clock/src/events/tanks/pod.rs) had a mass
of 0.79 t. Its body origin was 0.67 m from the pilot's feet. Even
with time to grip, the whole pod is too heavy. At 18 m/s² the
shared [lift check](../../crates/engine-rapier/src/spaceling/jetpack/carry.rs)
allows about 81 kg, reserving a third of the [grip force](../../crates/engine-rapier/src/spaceling/grip.rs)
for acceleration. A full pack and a clear route still matter.
In the [shared flight test](../../crates/engine-rapier/src/spaceling/tests/jetpack.rs)
the pilot carries a 75 kg piece of wood toward a target 3.8 m away
on both a stationary floor and a tilted, moving one.

In the [first workshop](spaceling-workshop.md) a 37.5 kg engine
can now leave the hatch as the pod withdraws. A pilot that has
already delivered a block to the floor can use it for a test stand.
With room to launch, it [turns the motor sideways](spaceling-workshop.md#turning-the-stand-into-a-sled),
pulls the peg and sends the block along the floor on the remaining
charge.
The 05:53:10 pilot still builds its shelter without a pod.

## Running the checks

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
cargo test --locked --profile ci -p scenario-clock --lib stranded::tests::jetpack
```
