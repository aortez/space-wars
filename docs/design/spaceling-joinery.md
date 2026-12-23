# A brace for the first step

A [second refuge](spaceling-base.md#choosing-a-second-refuge) leaves
the first step on its own. The pilot's weight used to hold it down.
A flood can now take it away.

At 12:32 the pilot goes back for one more piece of the original log.
It sets that piece beside the first step, joins the wood and anchors
the new piece to the digit. Then it flies upstairs. In a matched
downpour the empty step moves less than 2.4 cm. In the next shower it
supports the pilot for **56.18 seconds**. Release either joint before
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
   takes 7.5 cm of water.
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

The table below records the earlier opening. For the current
heavy storm, see the [12:32 return with grounded timber](spaceling-visits.md#when-does-loose-wood-count-as-a-roof).

We repeated these visits after [physical tank rounds](https://github.com/aortez/space-wars/pull/1083)
changed the opening duel. Use 16:9 and seed 6889. Hold the clock at
12:32:50. Two seconds after Tanks ends, run light rain through the
drain. Wait 162 ticks. Grow the evergreens for ten seconds and start
Falling. The first step reaches the 2 at tick 10,199. Count from there.
The second reaches the high shelf of the 3 at +1,741. The pilot starts
the extra trip at +2,101 and lets go at +2,652. It fits both joints
from +2,787 to +2,847 and goes back to the high shelf.

Start medium or heavy rain at +4,860. Wait 1,950 ticks after the
drain before light rain. Three seconds before that light rain,
change the reading to 12:42:50. This retires the upper shelter and
leaves the original support alone. The pilot chooses its actions.
Each shower and drain lasts 3,575 ticks at 60 Hz.

| First storm | Work on the 2 | Wet upstairs (s) | Wet in light rain (s) | On original step in light rain (s) |
| --- | --- | ---: | ---: | ---: |
| Medium | Both joints | 5.47 | 2.10 | 56.18 |
| Medium | Both released | 4.58 | 15.30 | 0 |
| Medium | Skip the extra trip | 4.72 | 5.83 | 0 |
| Heavy | Both joints | 12.78 | 2.05 | 56.18 |
| Heavy | Both released | 12.67 | 15.30 | 0 |
| Heavy | Skip the extra trip | 12.33 | 0 | 56.70 |

Wet time counts every tick that runoff reaches 5 cm up the boots.
The pilot remembers exposure after half a second of continuous
contact. The last column counts contact between the suit and the
first piece, including wet ticks. A pilot in flight can be dry.

**Do the joints matter?** In the [matched controls](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace.rs)
the pilot makes the whole trip and leaves. Release either joint or
both just before the first storm. Leave the wood, velocities and
controller alone. Even one release loses the step in either storm.
With both joints, the empty step moves less than 2.4 cm from its
starting point in either storm. In the light rain after heavy rain,
dry time balanced on support under cover rises from 40.80 seconds
with both joints released to 54.13 seconds with both intact. The
pilot can still close and reopen the same hand on the step.

**Is the extra trip worthwhile?** A separate control declines only
`brace_step` at the survey. That changes both the pilot's route and
what happens to the wood. The loose step washes away in medium rain.
In heavy rain it survives and gives the pilot a dry return. The brace
can hold the step in a wetter spot.

Repeat with 32.5, 45, 81 and 105 seconds between the drain and the
light shower. Retire the 3 three seconds before the second shower.
Count dry, balanced time on a covered ledge or recognized step over
both storms. Against releasing both joints the build wins six of
eight pairs and gains 54.03 seconds in total. Against skipping
the trip it wins three of eight and loses 0.70 seconds in total.
With the clock held steady and a 276-second gap the pilot uses the
upper step again and spends no time on the lower wood in either
light shower. These schedules share the opening storms.

## The running clock

Use 16:9 and seed 9715. Start at 05:53:10. Advance the reading once
per second through every event. Wait two seconds after Tanks and five
ticks after the light rain drains before starting Evergreen. Allow ten
seconds for growth before Falling. The first delivery on the 5 takes
10,791 ticks from the start of the simulation. Count from there. The
pilot puts a second piece on the 0 and moves it higher on that digit.

The [running tests](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace/running.rs)
check that the builder keeps hold of the cleat until it is standing
on the first step. The block tips off the edge. The pilot jumps onto
the cleat, turns and fits both joints at +2,975, still at 05:56:59.
It then returns to the 0.

- **Heavy at +70 seconds, then light after 45 seconds.** The pilot
  stays dry on the upper step. The second storm catches it over the 5
  with too little charge to reach the 0. It shelters on the lower wood
  for 51.98 seconds, including 0.60 seconds with wet boots. At 06:00
  the 6 lights a square in the same place, but the peg belonged to the
  5. The pilot flies clear. A second later both pieces of timber are
  more than 5 m below their old ledge, still joined. The pilot lands
  on the 6 and still remembers the high step.
- **Medium at +99 seconds, then light after 45 seconds.** The pilot
  gets 1.20 seconds of wet boots on the high step. The gauge on the
  low step saw a worse flood. Despite its wet visit, the pilot chooses
  the high step in the light shower and stays dry. Disabling the runoff
  comparison loses this preference.
- **Heavy at +60 seconds, then medium and light with 22-second gaps.**
  After two dry storms on the high step the pilot shelters on the
  lower one. It loses that step at six, lands on the 6, feels one
  second of wet boots and returns to the 0. It spends the final 45.25
  seconds sheltering on its high step.

Repeat with light, medium or heavy rain 81 seconds after first
delivery and light rain after a 15, 32.5, 45 or 81 second gap.
Across these twelve visits the builder stays dry in all 24 showers
and gains 22.50 seconds of dry footing over skipping the trip. The
other pilot stays dry in 15. The original step never supports the
builder during rain in these twelve visits. The extra trip can change
the landing upstairs too.

## What changed over five showers?

Run both clocks above. Let the pilot choose its actions. The control
declines only the brace trip. Use identical opening events, water
physics and weather in a pair. Use the [120 two-site schedules](spaceling-base.md#how-often-did-the-pilot-find-a-second-site)
for the first set, starting the running clock at 05:53:10 as above.
For the second set seed Python's `random.Random` once with `20261218`.
Run the moving clock for the first 60, then the fixed clock. For each
visit draw a wait after first delivery with `randint(120, 8040)`, one
gap to repeat after each drain with `randint(900, 5940)`, then five
amounts with `choice("LMH")`. The waits are in ticks.

**Did the wood stay put?** Count only pairs where the builder finished
both joints before the first storm. At each drain check physical support
under each of the two original boards at its own cell. A replacement
does not count. Arrows run from declining the trip to allowing it.

| Schedules | Clock | Built out of 60 | Both steps after one shower | Both after five |
| --- | --- | ---: | ---: | ---: |
| First | Fixed | 36 | 28 → 36 | 0 → 36 |
| First | Running | 35 | 16 → 35 | 0 → 0 |
| Second | Fixed | 44 | 29 → 44 | 1 → 38 |
| Second | Running | 38 | 14 → 38 | 0 → 0 |

Every running clock crossed 06:00 before the fifth drain. The new 6
could never keep the old peg. All 153 completed builds kept both
steps through the first drain. Only three of those pilots stood on
the original step for at least a second in total during showers two
through five. All three were on the fixed clock in the second set.

**Did the pilot stay dry?** Count dry, balanced time on a covered
cell or a recognized step. The cleat earns no shelter credit. A dry
shower has zero ticks of runoff at boot height. Include unfinished
work. Time changes are totals across pairs.

| Schedules | Gains | Ties | Losses | Dry showers | Change in dry footing (s) | Change in wet boots (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| First | 49 | 42 | 29 | 266 → 291 of 600 | +226.07 | −197.85 |
| Second | 44 | 28 | 48 | 254 → 293 of 600 | +52.35 | −99.02 |

The running clock gained 161.63 seconds of dry footing in the
second set. The fixed clock lost 109.28. Together the first showers
alone account for 52.22 seconds of the gain. The trip changes both
what gets fastened and where the pilot is caught in the rain.
A surviving platform can see little use.

### When a brace pays off

Hold 12:32:50 and start heavy rain 6,545 ticks after first delivery.
Follow with medium, heavy, medium and light. Leave 2,789 ticks
after each drain except the third, where a 2,400-tick wait catches
the pilot in flight with too little charge to reach the upper step.

In this [five-shower test](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace.rs)
the upper step is carried away in the fourth storm. After a fruitless
search the pilot is back on the floor. It lands on the original
step 185 ticks into the fifth shower and stays dry there for all
**56.50 seconds** that remain. Only now does the pilot record a dry
visit on the lower step.

Release either joint or both before the first storm and the lower
step goes in that storm. In all three controls the pilot has 3.18
seconds of wet boots in the light shower. Skipping the trip entirely
changes the pilot's route. The upper wood survives in this control.
The fifth shower is dry and the pilot gains 9.43 seconds of dry
footing across the visit. Extending the third gap to match the others
also leaves the builder with an upper step.

A second test starts heavy rain at +4,860, retires the upper digit
1,770 ticks after the drain and starts light rain three seconds later.
The pilot is diving near a tree. The [flight controller](../../scenarios/clock/src/stranded/flight.rs)
checks clearance for the next braking distance at each tick. The
pilot can climb and cross together, landing with about 8% charge.
Looking all the way to the ledge before moving across spent the 6%
reserve while still in flight.

### How often does the pilot build?

On the [two-refuge opening at 05:53:00](spaceling-base.md#did-the-wood-help),
the original remnant is hard to reach past a tree. The pilot finished
all 60 schedules in the first set there without fastening a brace.
The 05:53:10 visit above gives the pilot a different route to the
stock. These results measure what can happen once a pilot has built
a first step. They cannot predict how often construction happens in
a normal Clock session.

### Comparing complete versions

The controls above isolate the extra trip. For the effect of *all*
changes, including water and flight, run the first 120 schedules
with the previous two-site version and this one. Use 05:53:00 for
the running clock in this comparison. Both versions finished 118
pairs. In the other two the new pilot stayed and the earlier pilot
left by rescue beam. Count the completed pairs. The new pilot gained
dry footing in 52, tied in nine and lost in 57. Across those pairs it
lost 76.58 seconds of dry footing and spent 96.12 fewer seconds with
wet boots. The number of dry showers fell from 262 to 259 out of 590.
Time in flight can account for some of the difference.

### Earlier landing experiment

Before the tank rounds changed we repeated the
[20 fixed and 18 running clocks](spaceling-base.md#how-often-did-the-pilot-find-a-second-site)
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

## Scope

The [12:58 relocation visit](spaceling-base.md#the-1258-visit) still uses
one piece. With 81-second pauses it records 1,434, 1,267 and 801 wet
ticks in heavy rain, then zero in each of three light showers. Across
[all nine schedules](spaceling-base.md#matched-visits) at 12:58 the
pilot stays dry in all 30 light showers. Across the 72 other schedules
it gains 23.52 seconds of dry footing relative to the two-refuge
branch. Fifteen visits gain and 57 tie.

The two-step flight tests keep their steps loose by nudging the
remaining log at survey time. The bare-stone tests cover both a
natural visit to the bottom row and a directed flight to inspect a
lower ledge after two floods. The pilot decides how to respond to
the next shower in both cases. No matched visit uses these test
interventions.

The pilot cannot predict a digit change. A last-minute landing can
cost another flight. These comparisons end before the pilot learned
to [salvage the fallen pair](spaceling-salvage.md). It can now open
the seam once the peg is gone and both pieces rest together on
the floor or a low bank. A fastened step still resists the hand.

Run the shared fitting tests and Clock visits from the repository root.

```sh
export RUST_MIN_STACK=16777216
cargo nextest run --locked --cargo-profile ci --profile ci -p engine-rapier \
    --test-threads 3 --no-tests fail spaceling::tests::joinery
cargo nextest run --locked --cargo-profile ci --profile ci -p scenario-clock \
    --test-threads 3 --no-tests fail stranded::tests::wood::step::reuse
```
