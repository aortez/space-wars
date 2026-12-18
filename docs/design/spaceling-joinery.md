# A brace for the first step

A [second refuge](spaceling-base.md#choosing-a-second-refuge) leaves
the first step on its own. The pilot's weight used to hold it down.
A flood can now take it away.

At 12:32 the pilot goes back for one more piece of the original log.
It sets that piece beside the first step, joins the wood and anchors
the new piece to the digit. Then it flies upstairs. In a matched
downpour the empty step moves less than 2.4 cm. In the next shower it
supports the pilot for **56.68 seconds**. Release either joint before
the downpour and the pilot never gets a foot on the original step again
in that visit.

## How the pilot builds it

The [Clock planner](../../scenarios/clock/src/stranded/scavenging/step/brace.rs)
chooses the job. The [shared hand](../../crates/engine-rapier/src/spaceling/grip.rs),
jetpack, jump and physics do the work. In these visits there are three
pieces of loose wood, two shelters and one free hand.

1. **Check the empty step.** Six seconds into the watch on a higher
   step on another digit, check for a full pack, quiet floor and a
   steady footing. Finish any useful lift higher first. The original
   step must still rest flat on its ledge. Skip it if it soaked the
   pilot twice. Use the last complete shower. Did the peak on *each*
   half of the ledge exceed the unloaded step's draft? For a 37.5 kg
   step lying 50 cm across in the two-dimensional water model, that
   takes 7.5 cm of water. The two halves here saw 21.8 and 38.0 cm.
2. **Find stock.** The [cut](../../scenarios/clock/src/evergreen/crosscut.rs)
   must come from the matching three-quarter remnant on the floor.
   Take a quarter of that remnant, 28.125 kg of bare wood. Check the
   route and carrying charge before committing. Check the first step
   again during the approach and cut. If it shifts, cancel the cut
   even on the last tick of sawing.
3. **Put the block down.** On the wide approach, fly past the
   original step, land beside it and release the block. On the
   [tight approach](#the-running-clock), land on the step itself.
   Walk until the suspended center is within the first centimeter
   inside the near edge. Release the grip and let the block tip over.
   Losing the footing cancels the attempt. Neither method sets a
   final pose for the wood.
4. **Stand on the new block.** Wait for it to settle on the ledge,
   hop onto it and turn toward the original step. Reach down for a
   full second with the hand empty. Rain during fitting leaves two
   loose pieces. Two gold inlays mark the live joints.
5. **Leave the joint loaded.** Check the upper step again and fly back
   if possible. Count the work against the original watch. Resume the
   upper delivery record on return. The cleat never counts as a third
   shelter.

## What holds the weight

The [shared joinery](../../crates/engine-rapier/src/spaceling/joinery.rs)
takes two cut pieces and the surface they rest on. It uses the suit's
up direction and motion relative to that surface. Both boards need
actual contact with the same collider. They must be nearly level and
still, with the bottom corners at the seam within 1 cm of each other.
The balanced pilot stands on the cleat. Its free hand needs a clear
path to the step. Both work points must be within 65 cm of the suit.

The peg connects the new block to the supporting body. A stiff timber
joint connects the same block to the original step. Both use the
[wood load model](material-connection-loads.md). Installation preserves
the current poses and velocities. If the second joint cannot be made,
the first comes back out. An overload can break the work. The
[engine tests](../../crates/engine-rapier/src/spaceling/tests/joinery.rs)
include a tilted moving floor, an occupied hand, an incompatible fit,
an occupied joint identity and a destructive load. Clock supplies the
one-second work rule. Other scenarios can call the same fitting code.

The [ledge](../../scenarios/clock/src/stranded/ledges.rs) keeps the
peg after the builder leaves. While a perch or another visitor supplies
the solid square, the peg's root can remain without a duplicate
collider. The original step can lift slightly clear of the cell on
the springs. Check the live chain through the cleat, the top's speed,
the supported span and water at the boots before landing. A missing
cell retires the peg. The timber joint can survive the fall.

[Runoff](../../scenarios/clock/src/rain/wood.rs) now accounts for
several pieces at once. The old calculation represented only one.
Two of the eight drop collision boxes belong to the floor panels.
At most six pieces can occupy the other boxes. On each ledge the water
solver reserves a quarter of the width for flow and budgets each
box by its diagonal. A piece outside that displacement budget still
feels buoyancy. The matched visits below all use the same water rules.

## Choosing where to stand

An anchored step can stand empty when a loose one would float. The
pilot can use its own weight to protect the loose one. That breaks a
tie between otherwise equally good landings. A step already underfoot,
a direct flight and a better shelter record still come first.

For two steps without a proven dry visit, the pilot can also compare
[runoff at each installed height](../../scenarios/clock/src/stranded/shelter/gauge.rs).
On the same complete shower, prefer at least one second less water
over the boots with no more time over the visor. These are readings
at a fixed point above the wood. Only the suit's own contact can prove
a shelter. Moving wood still requires two good comparisons and keeps
the limit on peak depth.

The difference matters at 12:32. Start medium rain 3,131 ticks after
delivery, wait 2,435 ticks after the drain and run heavy rain. The
upper step sees a higher peak in the second storm, about 5.8 m
against 4.9 m below. Water reaches visor height for only 4.27 seconds
upstairs against 14.38 below. After another 2,435 ticks, the pilot
chooses the upper step in medium rain. Its boots get wet for 3.60
seconds. Using peak depth to choose between the steps had sent it
downstairs for 23.32 seconds of wet boots.

Rain can catch a builder standing on the new block. If it interrupts
the work, the pilot lets go. Once steady, it can return to the upper
step during the original watch. A pilot already sheltering on bare
stone or anchored wood gets one move for runoff. If no dry roof
qualifies, check the actual tops of the steps. After half a second of
wet boots, try a higher or level site on this digit. After a second,
consider the next digit if the step has kept the suit dry or beats
the one underfoot. A missing cell, shifting wood or rising water can
still divert the flight.

## The 12:32 comparison

Use 16:9, seed 6889 and the reading held at 12:32:50. Start Tanks,
wait three seconds after it ends, run light rain through the drain,
grow the evergreens for ten seconds and start Falling. The pilot
delivers the first step on the 2 at tick 8,320. Count from there.
The second step reaches the high shelf on the 3 at +1,736. The pilot
starts the extra trip at +2,096, opens its hand at +2,647 and fits
the joints from +2,782 to +2,842. It returns to the 3 before the
next storm.

Start medium or heavy rain at +4,860. Wait 1,950 ticks after the
drain before light rain. Three seconds before that light rain,
change the reading to 12:42:50. This deliberately retires the upper
shelter and leaves the original support alone. The pilot chooses its
actions. Each shower and drain lasts 3,575 ticks at 60 Hz.

| First storm | Work on the 2 | Wet upstairs (s) | Wet in light rain (s) | On original step in light rain (s) |
| --- | --- | ---: | ---: | ---: |
| Medium | Both joints | 6.55 | 2.03 | 56.68 |
| Medium | Both released | 6.45 | 5.83 | 0 |
| Medium | Skip the extra trip | 4.72 | 15.30 | 0 |
| Heavy | Both joints | 12.77 | 2.05 | 56.68 |
| Heavy | Both released | 13.22 | 5.83 | 0 |
| Heavy | Skip the extra trip | 12.33 | 0 | 56.07 |

Wet time counts every tick that ledge runoff reaches 5 cm up the
boots. The pilot's memory needs half a second of continuous exposure.
The support column counts the suit's actual contact with the first
piece, including wet ticks. Time in flight can be dry and unsupported.

**Do the joints matter?** In the [matched controls](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace.rs)
the pilot makes the whole trip and leaves. Release one or both joints
just before the first storm. Leave the wood, velocities and controller
alone. Even one release loses the step in both storms. With
both joints, peak load utilization in heavy rain reaches 32% at the
peg and 15% at the seam. In the next shower, dry time balanced on
support under cover rises from 50.63 to 54.63 seconds. After the
measurement the test can close and reopen the same hand on the step.

**Is the extra trip worthwhile?** In a separate replay, decline only
`brace_step` when the pilot considers the extra trip. The pilot and wood
can then take different paths. Medium rain washes the empty step into
the fallen branches. Heavy rain lifts it 3.02 m, then leaves it 70 cm
to the right on the same ledge. This time the unfastened piece gives
the pilot a perfectly dry return. The brace buys stability and can
also hold a step in the wetter spot.

Repeat with 32.5, 45, 81 and 105 seconds between the drain and the
light shower, changing the reading three seconds before the shower
each time. Count dry, balanced ticks on a covered perch or recognized
step across both storms. In eight pairs the build wins seven and
loses one against releasing both joints, gaining 57.75 seconds in
total. Against skipping the trip it wins five and loses three, gaining
21.65 seconds. These schedules share their first storms. They test
sensitivity to timing.

With no clock edit and a 276-second pause, the pilot uses the
braced step for just over 56 seconds after either downpour. With
both joints released it spends no time on the original wood. During
a low return near a tree the [flight controller](../../scenarios/clock/src/stranded/flight.rs)
checks the next braking distance for clearance every tick. That lets
it climb and cross together while keeping the usual fuel limit.

## The running clock

Use the same event sequence with seed 9715 and start at 05:53:40.
Advance the reading each second. The pilot builds on the 5, then
the 0. The [running tests](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/running.rs)
check that the hand stays closed until the pilot stands on the
original step. The new block tips off the edge at 05:57 and the pilot
jumps onto it. Start the first storm 81 seconds after the first delivery.

- **Heavy, then light after 2,120 ticks.** The pilot stays dry on the
  0. The second shower catches it flying above the 5 with too little
  charge to reach the upper step. The lower step supports it for
  48.93 seconds, including 0.60 seconds of wet boots. When 05:59
  turns to 06:00 it flies clear. The 6 lights a square in the same
  place but the peg belonged to the 5. A second later the joined
  pieces are more than 5 m below their old ledge. The pilot finds a
  bare landing on the 6 and still remembers the step on the 0.
  Skipping the trip leaves the pilot closer to the 0. It gets 3.17
  more seconds dry on support in the second shower and 2.68 more
  across both.
- **Medium, then light after 81 seconds.** The upper piece stands on
  end on a ledge that was dry before construction. The suit is wet
  for 30 ticks. The [gauges](../../scenarios/clock/src/stranded/shelter/gauge.rs)
  at the two installed heights record 29 ticks over boot height on
  the 0 and 1,040 on the 5. Gauges measure fixed locations. The suit
  moves. The pilot prefers the less flooded step over the untested
  lower one and stays dry through 06:00. Without the upper reading it
  picked the lower step and spent 521 ticks wet. Only actual visits
  can prove a shelter.
- **Three landings.** In a fresh visit start heavy rain at +3,633
  ticks, then medium and light, each 1,273 ticks after the last
  drain. The pilot stays dry on the 0 during both early storms.
  Light rain starts at 05:59:54. The pilot lands on the braced step
  with 11% charge. It has 77% by six. It flies to bare stone on the
  6, gets a second of wet boots, then flies back to the 0 and stays
  dry on the upper step for the final 45 seconds. Staying under the
  roof on the 6 had meant 11.90 seconds of wet boots.

Repeat with light, medium or heavy rain followed by light rain after
15, 32.5, 45 or 81 seconds. All twelve second showers are dry with
and without the extra trip. Across the 24 showers the build gives
0.57 seconds less dry time on support than skipping the trip.
Construction is useful when the pilot needs the lower step.

## What changed over five showers?

We replayed the two clocks above with the job allowed and with the
pilot declining only the brace trip. We kept the water solver, starting
conditions, rain amounts and waits the same in each pair. The pilot
made its own choices in both. Some showers came before the pilot
could finish the second refuge.

**Did the wood stay put?** Count only pairs where the pilot finished
the brace before the first shower. At the end of the drain, check for
contact between each of the two original steps and its own supporting
cell. A replacement on the same ledge earns no credit. The arrows run
from skipping the trip to allowing it.

| Schedules | Clock | Completed out of 60 | Both steps after one shower | Both after five |
| --- | --- | ---: | ---: | ---: |
| Original | Fixed | 36 | 28 → 36 | 0 → 34 |
| Original | Running | 35 | 10 → 35 | 0 → 0 |
| Fresh | Fixed | 44 | 29 → 44 | 2 → 39 |
| Fresh | Running | 38 | 7 → 38 | 0 → 0 |

In all 153 completed builds, both steps were still there after the
first drain. Every running clock crossed 06:00 before the fifth drain.
The new 6 could never keep the old peg.

**Did the pilot stay dry?** Count all 120 pairs per set, including
unfinished work. A gain means more dry, balanced time on a covered
cell or a recognized step across the five showers. The cleat earns
no shelter credit. A dry shower means zero ticks of runoff at boot
height. Changes in seconds are totals across each set.

| Schedules | Gains | Ties | Losses | Dry showers out of 600 | Change in dry footing (s) | Change in wet boots (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Original | 36 | 42 | 42 | 264 → 278 | +76.78 | −148.38 |
| Fresh | 36 | 27 | 57 | 261 → 268 | −125.80 | −13.32 |

The fresh schedules gave the pilot seven more dry showers but cost
it an average of 1.05 seconds of dry footing per five-shower visit.
The first showers alone cost 114.52 seconds across these pairs.
Rain can catch the pilot working or on the return flight. On the
fixed clock it gained 37.70 seconds over the four later showers.
On the running clock it lost 48.98 seconds over those showers.

The [original 120 schedules](spaceling-base.md#how-often-did-the-pilot-find-a-second-site)
helped us choose how to approach the steps. Both sides of all 120
pairs finished here. We drew another 120 after settling on
those rules. Seed Python's `random.Random` once with `20261218`. Use
the running clock for the first 60, then the fixed clock. For each
visit, draw the wait after first delivery with `randint(120, 8040)`,
one gap to repeat after each drain with `randint(900, 5940)`, then
five amounts with `choice("LMH")`. The waits are in ticks.

### When a brace pays off

A step can hold through a storm and see little use. In the 82 fresh
visits with a completed brace, seven pilots spent at least a second
in total on the original step during showers two through five. In
the matching visits without the job, two did.

One of the seven gives the pilot a reason to return without changing
a digit. For [the five-shower test](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace.rs),
hold 12:32:50 and start the first downpour 6,545 ticks after
delivery. Leave 2,789 ticks after each drain. Use heavy, medium,
heavy, medium and light rain.

The pilot shelters on the upper step in the first three storms. In the
fourth, it has too little charge to get there. Runoff carries the
empty upper step away. After a fruitless search the pilot is back on
the floor. The light shower sends it straight to the original step.
It lands 185 ticks into the shower and stays dry there for all
**56.50 seconds** that remain. Only now does the pilot record a dry
visit to the first step.

- **Skip the trip.** The lower step washes off during the second
  shower. The upper step goes in the fourth. The pilot spends 13.05
  seconds wet on bare stone in the fifth. Over all five showers,
  building the brace gains 21.97 seconds of dry footing.
- **Build, then release either joint or both before the first storm.**
  All three replays lose the lower step in that first storm. Each ends
  with the pilot spending 13.05 seconds wet in the light shower.

In another visit at the same reading, wait 3,715 ticks, then use a
gap of 4,442. Start with two light showers, then heavy, medium and
medium. The builder loses the upper step in the third storm. It uses
the lower one in the last two and gets soaked both times. Skipping
the trip leaves the upper step in place. The builder loses 42.97
seconds of dry footing over the five showers. The brace can hold a step
in a place where the pilot still gets wet.

### Landing on the brace

We also repeated the [20 fixed and 18 running clocks](spaceling-base.md#how-often-did-the-pilot-find-a-second-site)
with three heavy showers and two light ones, 81 seconds after delivery
and after each drain. Relative to the previous two-site pilot at
`d58a8dae`, 35 visits tied on dry footing, two gained and one lost.
Both versions kept the boots dry in 73 of 190 showers. This comparison
includes the new water and flight rules.

The loss was at 12:32. In the third downpour the pilot reached the
ledge just as the step flooded. It landed on the smaller block. Its
boots were wet for 22.18 seconds. A trial in which it walked to the
higher step at up to 0.5 m/s put its boots in water for 23.22 seconds.
Walking only when the top looked dry gave 23.62 seconds. We left both
rules out. The pilot can still correct a slow drift once it is on
the step. It gets no credit for using the step while standing on
the brace.

## Scope and next test

Of the [55 starts with a first delivery](spaceling-base.md#how-often-did-the-pilot-find-a-second-site),
two builders cut wood for a second refuge. Both also finished a brace
within 81 seconds of first delivery. These are selected simulations
with staged weather. They do not estimate the likelihood of seeing a
build in normal play.

The [12:58 relocation visit](spaceling-base.md#the-1258-visit) still uses
one piece. With 81-second pauses it records 1,434, 1,267 and 801 wet
ticks in heavy rain, then zero in each of three light showers. Across
[all nine schedules](spaceling-base.md#matched-visits) at 12:58, the
pilot stayed dry in all 30 light showers. The two-step flight tests
keep their steps loose by nudging the remaining log at survey time.

The pilot cannot predict a digit change. A last-minute landing can
cost another flight. It can still reach a fastened step with the hand,
but it cannot undo a joint or recover a joined pair. The next useful
test is to lose the peg while keeping the seam, find the pair after
the fall and salvage a usable step without cutting fresh wood.

Run the shared fitting tests and Clock visits from the repository root.

```sh
export RUST_MIN_STACK=16777216
cargo nextest run --locked --cargo-profile ci --profile ci -p engine-rapier \
    --test-threads 3 --no-tests fail spaceling::tests::joinery
cargo nextest run --locked --cargo-profile ci --profile ci -p scenario-clock \
    --test-threads 3 --no-tests fail stranded::tests::wood::step::reuse
```
