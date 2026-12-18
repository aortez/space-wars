# From a step to a base

At 12:58 the spaceling can improve its shelter with one piece of wood.
A step that worked in light rain floods twice. The pilot steps down,
picks it up, flies to a different part of the 5 and climbs back on.
The wood supports it throughout the next downpour and keeps its
boots dry in three later light showers.

On two other clocks the pilot can build a [second refuge](#choosing-a-second-refuge).
It leaves its first step in place, cuts another piece and carries it up
another digit in two flights. On the running clock the new step keeps its
boots dry for all but 29 ticks of a heavy shower. At 12:32 the pilot
[uses both steps in successive showers](#two-showers-two-landings).

## What counts as progress

| Goal | How to tell it worked |
| --- | --- |
| Keep a home | Leave the step, explore and land on the same body in a later storm. If the step falls, [recover or replace it](spaceling-scavenging.md#repairing-a-lost-step). |
| Improve a home | After two floods, reuse an intact step on a better ledge. Beat the old site in a matched downpour and stay dry in the next light shower. |
| [Save a second piece](#choosing-a-second-refuge) | Choose a second trip and a safe place for the spare. Revisit both pieces after the drain. When the pilot cannot save both, favor the footing that keeps it drier. |
| Build with both pieces | Try a brace or [counterweight](spaceling-scavenging.md#can-a-second-piece-hold-the-roof-up). Measure dry time and stability with both pieces, then repeat without the second. Keep the improvement only if the second piece makes a difference. |
| Work toward escape | Use the sheltered site to work on salvaged parts. Demonstrate the same useful job in Spacewars, then use the repaired equipment to leave under power. |

The pilot can now choose and use two separate sites. Light rain can
leave both pieces in place. The empty first step washed away in the
two matched downpours. A build in which the two pieces work together
is still ahead.

## The 12:58 visit

Use the [first shower sequence](spaceling-scavenging.md#does-the-step-help)
at 16:9 with seed 102139 and the time held at 12:58:50. Start light rain
252 ticks (4.2 seconds) after Tanks ends. As soon as the shower drains,
preview Evergreen, then Falling after its ten seconds of growth. Wait
81 seconds after the first delivery and after each drain. Start three
heavy showers, then three light ones. The [relocation test](../../scenarios/clock/src/stranded/tests/wood/step/reuse/relocate.rs)
follows this visit through the first of those light showers. The pilot
chooses its movements and the piece.

The opening matters. [Physical tank rounds](https://github.com/aortez/space-wars/pull/1083)
changed where the pilot starts and which wood falls. With the original
three-second pause the pilot survives the fight and rain, then dies
during Falling on both versions. The 4.2-second pause gives it a chance
to build. These comparisons measure what happens once it has a step.

The first light rain reached 20.4 cm on the chosen half of the original
ledge and 13.3 cm on the alternative. The 25 cm step could handle either.
After construction the pilot got wet on the step for 23.90 seconds in the
first downpour and 21.12 in the second.

The pilot needs two kinds of evidence before it will risk a move.

- [Shelter history](spaceling-scavenging.md#which-shelter-is-worth-another-visit)
  records actual wet boots while the balanced pilot is supported by this
  wood on this ledge. Half a second of continuous wet boots counts as
  one exposure. A single long flood can only count once.
- [Runoff measurements](../../scenarios/clock/src/stranded/shelter/gauge.rs)
  compare each eligible half-ledge on that digit at the original step
  height plus 5 cm. A candidate must have done at least as well in the
  first shower and had no higher peak in either of the last two storms.
  In each it must save more wet ticks than the minimum crossing time.
  Missing or unequal observation counts rule out a comparison.

The [builder](../../scenarios/clock/src/stranded/scavenging/step/relocate.rs)
checks for a stable site at least as high, with no more headroom and
enough room to pick up and fly the load. For each site it takes the
smaller saving from the two storms. It chooses the site with the largest
such saving and breaks ties by flight cost. An accessible, proven bare
roof with as little headroom can spare the pilot the work. Changing the
digit clears its measurements.

At the next quiet pause the pilot backs off the wood until its boots
are on the block. It turns, grips the same offcut and takes off with
the [ordinary loaded flight controls](../../crates/engine-rapier/src/spaceling/jetpack/carry.rs).
The trip from column 3 to column 1 takes 351 ticks, or 5.85 seconds.
On release, the wood leans against the suit, then rolls upright as
the pilot jumps. The pilot follows the rolling top. The extra height
helps here, but the pilot cannot count on landing a piece on end.

We ran each schedule with the move enabled, with only that decision
disabled, and on `62a02d4a` before relocation. The latter two runs
agreed on boot exposure, support and destination for each storm.
The comparison pilot can choose an alternative roof.

| Pause after Tanks | Where the pilot went without the move | Wet in third downpour without the move | Wet after moving | Later light showers completely dry, without → with |
| --- | --- | ---: | ---: | ---: |
| 4.2 s | Another digit | 15.95 s | 13.35 s | 0 → 3 of 3 |
| 6.6 s | Another digit | 11.20 s | 13.50 s | 0 → 3 of 3 |
| 10.2 s | Original step | 23.12 s | 13.35 s | 3 → 3 of 3 |

The 10.2-second opening compares standing on the same wood at the
two sites. The move saves 586 wet ticks. The 6.6-second opening shows
the tradeoff. The other roof kept the boots drier in the downpour,
but the new step protected the pilot better in the light rain. In
each opening the moved wood supports the pilot for all 3,575 ticks
of the third storm and drain.

Before the change to tank rounds, the three-second opening gave
24.80 seconds of wet boots without moving and 13.35 after moving.
To separate the effects of the move and the roll, we varied the target
stance at pickup from 55 to 60 cm from the center of the wood, in 1 cm
increments. The usual target is 58 cm. At 55 cm the wood stayed flat,
a little farther left on the same ledge. The pilot spent 20.60 seconds
wet and stayed dry through all three light showers. At the other five
settings the wood stood upright and wet time was 13.35 seconds. This
checks the sensitivity of one visit. The pilot has no control that
sets a piece upright.

## Interruptions and returns

In the original visit we started light rain at 19 different points
around pickup, flight and landing. Before the hand closes, the pilot returns to the old step.
With the wood in hand, it can finish the trip if the destination stays
dry. In all 19 visits it finished on the same piece with dry boots.
Losing the digit in flight still releases the wood with its own momentum.

A better ledge can be farther away when the next storm starts. The
[return flight](../../scenarios/clock/src/stranded/flight.rs) can include
a stop for charge. In the air the pilot can land short on the same row,
or finish descending to a dry floor panel that puts a proven step in
reach. From a standing start, the pilot only plans two flights for a
proven step. It chooses a covered stop that minimizes the charge needed
for the more expensive leg. In either case it checks the wood again
and the suit has to recharge on actual support.

The ground return test uses the 4.2-second opening twice. After 81
seconds the pilot gets one light or one heavy shower on the step.
The test sends it via the 2 to the same far bank and gives it four
seconds there. The next shower is light in both visits. From the
floor it flies twice to reach the proven step, keeping dry, or once
to a different roof if the step flooded.

## Matched visits

We replayed the same seeds, clock readings, layouts and event times with
and without the changes. The weather is staged. The counts below concern visits
that already produced a step. Varying timing on a single build tests
returns from different places. It does not measure how often an
arbitrary fight will leave a builder.

We check runoff 5 cm up the boots through the entire shower and drain,
including the approach. Separately, we count dry time with real support
and a balanced suit under a roof. Waiting to recharge under cover can
count. Flying over water earns no shelter time.

At 12:58 we also tried 45, 56 and 81 seconds between storms, always
starting 81 seconds after delivery. For each gap we tried three heavy
then three light, two heavy then four light, and two light then three
heavy then one light. In the 4.2-second opening the pilot gained dry
time under cover in all nine visits. Five of six third downpours
improved and one tied. The pilot stayed completely dry in all 30
light showers, up from 25. Across those nine schedules the pilot
gained 6,185 ticks (103 seconds) dry, balanced and under cover.

We also repeated the 72 schedules below with the 4.2-second opening
on `62a02d4a` and with relocation. All 72 pairs reached the same first
delivery. The pilot finished all 63 moves it attempted.

| Result across the 71 pairs that completed all five storms | Before | With relocation |
| --- | ---: | ---: |
| Dry and supported under cover | 917,742 ticks | 963,634 ticks |
| Light showers with dry boots throughout | 126 of 143 | 132 of 143 |
| Wet ticks in heavy rain | 207,777 | 178,828 |

Dry shelter time improved in 60 pairs, tied in eight and fell in
three. The largest loss was 833 ticks (13.88 seconds). Wait 3,881
ticks after delivery and 2,501 between showers, then run two light,
two heavy and one light.

In the other pair the earlier pilot beamed out during the third
shower. With relocation it finished all five. To see this, wait
5,713 ticks after delivery and 4,349 between showers. Run two
medium, two heavy and one light.

### Earlier visits

The broader survey below, the hour change and the initial spare
experiments used the earlier tank fight. We compared `8f3f4b90` with
`55995cbe`. To repeat them, use those revisions and start the first
rain three seconds after Tanks ends. In the nine original 12:58
visits all 30 light showers stayed dry in both versions. Four of six
third downpours improved and two tied.

We then varied the wait before the first shower and the gap between
showers. Each row counts whole visits. A gain means more time balanced,
dry and under cover across the visit. The middle three columns compare
with the earlier controller.

| Starting conditions | Visits | Gained | Tied | Lost | Light showers with dry boots throughout, before → after |
| --- | ---: | ---: | ---: | ---: | ---: |
| 12:58, varied timing and rain | 72 | 60 | 8 | 4 | 133 → 139 of 144 |
| 20 more fixed clocks, three heavy then two light, 81 s waits | 20 | 4 | 16 | 0 | 27 → 31 of 40 |
| Five of the builds where we saw moves, varied timing and rain | 50 | 40 | 8 | 2 | 74 → 89 of 108 |
| Running clocks, three heavy then two light, 81 s waits | 18 | 1 | 17 | 0 | 30 → 30 of 36 |
| Ten storms per visit on eight of the clocks above | 24 | 17 | 6 | 1 | 47 → 56 of 72 |

At 12:58 the pilot moved 64 times in 72 visits. All 64 trips finished.
Across 156 heavy showers, total wet time fell from 3,560 to 3,066 seconds.
Two light showers that used to stay dry cost 57 and 10 wet ticks while
the pilot was still trying to get home.

The largest loss in light rain was at 12:59:50, seed 6889. Wait 1,964
ticks after delivery and 4,804 ticks between showers. Alternate medium
and heavy twice, then try light rain. The pilot could no longer reach
the moved step on the 2 in one flight. It spent 15.65 seconds wet on
the 9, up from zero. Always making a second flight to a recently flooded
step helped in this case, but made things worse when we substituted
medium or heavy rain. The pilot has no forecast.

We also tried keeping the step within range during fair weather.
Preferring outings that allowed a flight home on a full charge fixed
the 12:59 case. So did budgeting for the whole round trip. Both cost
the pilot a dry light shower in the 72 visits at 12:58. Total wet time
in those light showers rose from 26.52 seconds to 37.32 and 40.55
respectively. We kept the pilot's usual choice of places to explore.

In the ten-storm visits no pilot moved an intact step more than once.
Keeping the wood through the whole visit was harder. At 12:58, rain
caught the pilot on the far bank with 27% charge in the eighth storm.
It found another roof but lost the wood. The last two light showers
cost 14.58 seconds of wet boots between them. Across the 24 visits,
more light showers stayed completely dry, yet total wet time in light
rain rose from 110.47 to 113.52 seconds.

<details>
<summary>How to repeat the timing experiments</summary>

Use a 16:9 clock. Each visit starts from the first delivery. Draw two
integers in sequence with Python's `random.Random`. The first is the
wait after delivery. Repeat the second after every drain. All ranges
are inclusive, in ticks at 60 Hz. L, M and H mean light, medium and heavy.

- For the 72 visits, seed the generator once with 100733. Draw from
  1,800–7,200 and 900–6,120. Cycle through HHHLL, HHLLL, LLHHL, MMHHL,
  LHMHL and MHMHL twelve times.
- For the 50 visits, seed once with 531715. Draw from 600–7,200 and
  360–6,360. Use simulation seed 102139 at 12:58, 04:58 and 16:55, then
  seed 6889 at 12:32 and 12:59, all at second 50. At each clock use
  HHHLL, HHLLLL, LLHHHL, MMHHL, LHMHL, MHMHL, HHHML, LLHML, MMLLL and
  HHMLL in order. These visits helped us choose the recharge stops.
- For the ten-storm visits, use those five fixed clocks plus 14:51:10
  with seed 102139 and 05:53:40 and 00:49:20 with seed 9715, all three
  advancing once a second. Wait 81 seconds before the first storm and
  32.5 seconds after each drain. Try HHHLLHHMLL, HHHHHHHHHL and
  MMHHLLMMLL at each start. The eighth-storm loss above was in the
  first sequence.

</details>

## When the hour changes

We tried the three heavy and two light showers on another 18 builds
with the clock running. Only one pilot moved the wood. Start at 14:51:10
with seed 102139, advance once a second and use the same 81-second waits.
The pilot finishes its first step at 14:53:15. The second trip starts
at 14:57:59 and finishes at 14:58:04. The 5 stays put as the 7 changes.
The third downpour costs 13.48 seconds of wet boots, down from 24.37.

At 15:00 the 0 replaces the whole 5, even the bottom row that still
looks lit. The pilot flies clear. The step falls, slides toward the
center and goes down the drain. Once the floor closes the pilot searches
below the old step, gives up and later shelters on the hour digits.
Both later showers stay dry. No pilot here predicts the next digit.

## Where to keep a spare

These early trials used a driver to request extra jobs. The
[autonomous visits below](#choosing-a-second-refuge) leave the jobs to
the pilot.

We looked at 55 builds. At first delivery, every one had a loose
segment that could yield a 37.5 kg cut. The pickup and lift checks
found a route to another measured site in just two builds. After a
heavy shower and drain, 49 builds had no loose segments left. Only
three still had a light cut available and none had a route to another
measured site. A builder that waits for the first flood will often
have lost its chance to collect a spare.

In a separate experiment we assigned a second job and kept both
delivery records outside the pilot. We used 12:32:50 with seed 6889
and a running clock starting at 05:53:40 with seed 9715. We requested
the job 4, 10 or 30 seconds after the first delivery. The pilot picked
the log and destination, made a second cut and flew it to another digit.
Light rain started 81 seconds after the first delivery. After the drain
we asked for a return to the first step and then to the spare. All six
trials ended with a full second of balanced contact on each piece.

At 12:32 the empty first step shifted 35 cm during light rain. In medium
and heavy rain it left the ledge altogether. We repeated those storms
with the pilot back on the first step. This time the first step stayed
put and the empty spare washed away. On the running clock both pieces
were gone after heavy rain whichever one the pilot chose.

### A second lift can save the spare

On the running clock the first step is on the 5. The pilot sets the
spare on the bottom of the 0. We assigned one more job, moving the
spare 12 m higher on the same digit. We used the same pickup, grip,
loaded flight and climb as for a flooded step. After a return to the
first step, the spare weathered the storm on its own.

| Spare location on the 0 | Pieces left after heavy rain | Seconds with wet boots |
| --- | ---: | ---: |
| Bottom row | 0 | 10.63 |
| Upper right | 0 | 10.63 |
| Upper left | 2 | 24.45 |

These three runs started the second job four seconds after the first
delivery, requested any extra lift at tick 1,360 and sent the pilot
back to its first step eight seconds before the downpour. On the upper
left the spare shifted about 45 cm. The pilot flew back after the drain
and landed on the same body. In the two runs that lost both pieces,
the pilot got off the first step and sheltered on that upper left ledge
instead. Storing wood there used a good escape route.

We tried both halves of that ledge, starting the flight back to the
first step 4, 5, 8, 12, 20 or 31 seconds before light, medium or heavy
rain. All 36 variants ended with both pieces supported and a successful
visit to each. These repeat one layout with **assigned destinations**.

### Which step should the pilot stand on?

We repeated the upper left run but left the pilot on the spare. During
the same heavy shower it spent just 37 ticks wet, or 0.62 seconds. Its
first step washed away. The spare supported the pilot throughout the
storm and drain. In this visit the second piece is most useful as a
second shelter.

## Choosing a second refuge

The [pilot](../../scenarios/clock/src/stranded/scavenging/step/backup.rs)
checks for a spare six seconds into the watch on a new step. It needs a
quiet floor, a full pack and a steady footing. It will pass up the job if
a reachable roof at least as low has already kept it dry. It has no
forecast or knowledge of the next digit.

1. **Find a route before cutting.** Use the ordinary pickup and lift
   checks on another loose log. Look for a higher sheltered ledge on
   the staging digit, separate from the home digit. Require less
   headroom, fewer than two changes to the digit and a full 20 seconds
   of readings during rain. Both halves must have collected less water
   than the thickness of the flat piece. Prefer the lower peak, then
   the cheaper lift.
2. **Stop and reassess.** Fly to the lower ledge, release the piece,
   climb onto it and recharge. Check the original step still has
   support. Recheck the grip stance, the actual mass and position of
   the cut, the flight path and charge for the second lift. Step off,
   take hold again and aim for the drier half upstairs. The hand,
   jetpack and jump use the [shared controls](spaceling-scavenging.md#one-job-four-starts).
3. **Scout without wood if the cut is impractical.** At the end of the
   watch, consider a higher ledge where the roof or gap saw water but
   neither half collected a centimeter. Check clearance and range.
   Only make the outing if the best candidate is on another digit.
   The bare ledge earns its reputation when the pilot actually stands
   there in rain.

The [shelter record](../../scenarios/clock/src/stranded/shelter.rs) keeps
the site, delivery and runoff comparisons for each piece. The job shown
in `clock state` is still the latest one. On a return, the pilot checks the
actual body, its support, a level top, headroom and current water. It
keeps a valid target in flight. Otherwise it favors the step already
underfoot, then a direct flight, past protection and lower charge cost.
When an overhead branch blocks a climbing approach, the pilot can gain
height beside it before crossing. Changing one digit retires only that
digit's steps and measurements. The pilot can reuse either step, but
[repairing a lost piece](spaceling-scavenging.md#repairing-a-lost-step)
still starts from the latest delivery.

### Did the wood help?

Use the same [initial storm and fallen tree](spaceling-scavenging.md#does-the-step-help)
at 16:9. Start at 05:53:40 with seed 9715, advancing every 60 ticks, or
hold 12:32:50 with seed 6889. Wait 81 seconds after first delivery. Run
each rain amount from a fresh start. Values are seconds with wet boots
through the shower and drain, at 60 Hz. The first column of results is
the one-step controller at `55995cbe`. For the middle column only, give
that controller the upper destination seven seconds before rain with
no second piece. In the last column the pilot picks every destination
and action.

| Start | Rain | One step | Bare upper ledge, assigned | Second step, autonomous |
| --- | --- | ---: | ---: | ---: |
| 05:53 | Light | 0.32 | 0.00 | 0.00 |
| 05:53 | Medium | 8.83 | 1.20 | 0.53 |
| 05:53 | Heavy | 7.03 | 1.08 | 0.48 |
| 12:32 | Light | 0.35 | 4.67 | 0.00 |
| 12:32 | Medium | 20.82 | 14.28 | 4.70 |
| 12:32 | Heavy | 25.78 | 21.25 | 12.95 |

At 05:53 the site accounts for most of the gain. At 12:32 the wood
contributes another 8.30 seconds in heavy rain. The piece rolls upright
in both builds. Its orientation and the displaced water are part of the
result. The first step still had real support after both light showers.
It lost that support in all four medium and heavy showers.

Giving the bare ledge as a destination six or six and a half seconds
before rain produced the same wet times in all six comparisons. At five
and a half seconds the pilot was already on another flight. We excluded
that start because the comparison needs an idle pilot.

### Two showers, two landings

Hold 12:32:50 with seed 6889. In this
[replay](../../scenarios/clock/src/stranded/tests/wood/step/reuse/backup.rs),
start light rain 131 seconds after the first delivery. From the floor,
the step on the last 2 costs less charge to reach. The pilot lands on
it and gets wet for 21 ticks, just as it did with one step.

Start a second light shower 492 ticks after the drain. This time the
pilot is in flight above the 2 with 40% charge. Only the higher step
on the 3 is in range. The pilot turns, lands with 9% left and stays dry
through the shower and drain. With only the first step it got wet for
96 ticks. The empty first step shifts about 40 cm, but both pieces
still have support. The pilot now has a record of dry shelter on each.

Starting that second shower six ticks earlier or later gives the same
choice. Twelve ticks either way and the pilot returns to the first
step instead. After a much longer pause of 508 seconds, the pilot is
across the clock and takes a bare roof on the 1. Both steps survive
that shower too. These timings were chosen to test the routes.

A separate test on the running clock changes the hour after light rain
to retire the 0 while keeping the 5. The pilot loses the second step's
record and returns to the first piece on the 5.

### What if rain interrupts the work?

A shower during a second cut sends the pilot back to shelter. With a
piece already in hand the pilot can finish a lift while its landing
stays dry. A shower between lifts gives it fresh readings. If both
halves of the lower shelf flooded above the flat piece, one side
upstairs that stayed below that depth can justify finishing the lift.

At 12:32 start light rain 1,395 ticks after delivery. The pilot is
walking off the staging step to get a grip. Its boot still touches the
wood. Accepting contact alone left it beside the step for the whole
shower, wet for 811 ticks. Checking the usual landing speed and position
brings it back onto the wood in 66 ticks. It gets wet for five ticks.
The higher ledge saw peaks of 44 cm and 12 cm. The pilot places the
same piece on the right, the drier half. Start heavy rain 1,190 ticks
after the drain. It stays on the step and gets wet for 12.50 seconds.

An abandoned cut also leaves the original delivery available for work.
At 12:32 wait 551 ticks, then use light, medium, heavy, medium and light
rain, with 1,226 ticks after each drain. The pilot moves the first step
up the last digit after two floods. The second medium shower costs 2.30
seconds wet. In a trial that could only move the latest delivery, it
spent 18.92 seconds wet on the original ledge.

### Choosing a landing during a dive

On the running 05:53 clock, wait 5,510 ticks after the first delivery.
Use heavy, heavy, light and heavy rain, waiting 5,650 ticks after each
drain. At 06:05:25 the fourth shower catches the pilot moving away from
the second step at 10 m/s and falling at 19.25 m/s. Even with 88% charge
it cannot turn back and make the crossing in one flight.

The [flight estimate](../../scenarios/clock/src/stranded/flight.rs)
allows for the time and distance to reverse direction, and the thrust
needed to stop falling. The pilot lands on a closer ledge in the same
row of the 0, recharges and takes off again. It reaches shelter on the
wood 552 ticks into the downpour with 8% left. In 17 replays with the
last gap varied by up to 48 ticks in steps of six, four pilots needed
the rescue beam when the estimate ignored the turn. All 17 completed
the visit with the turn included.

Even with room to stop, the speed already gained changes the cost of
a landing. For a 24 m drop straight down, coasting and braking from
rest takes about 35% of a pack including the landing reserve. Starting
at 20 m/s downward takes about 41%. A pilot with 40% left passes up
that diversion.

A second route tests which lower ledges are still safe. Wait 3,649
ticks after delivery, then use medium, light and light rain with gaps
of 5,095 ticks. At the start of the last shower the pilot is already
braking over a dry floor panel. It can use the landing reserve to finish
the descent, recharge and go for shelter. Starting the shower one
second earlier puts a ledge just below its boots. Even full thrust
cannot stop it before impact. The pilot passes up that landing. For
a more distant ledge it can dip below the top and climb back up beside
it, provided it has room to clear the edge and charge for the climb.

We tried 72 starts for that third shower and 52 for the fourth on
the other route. All 124 pilots completed the last storm without
a knockdown or rescue. In the light rain 51 stayed completely dry.
In the heavy rain every pilot got wet, for at most 2.80 seconds.
These tests concentrate on two difficult approaches.

To repeat them, vary only the wait before the last shower. For the
third, use 5,035–5,161 ticks in steps of six and every tick from
5,030 to 5,088. For the fourth, use 5,602–5,698 in steps of six and
every tick from 5,645 to 5,685. Count each start once.

### How often did the pilot find a second site?

We replayed 55 visits in which the pilot had already built a step.
There were 29 running clocks and 26 fixed ones. One fixed clock used
a 4:3 display. The rest used 16:9. We started one downpour 81 seconds
after the first delivery.

Two pilots built a second refuge. Six others scouted a different roof
without moving more wood. All eight gained dry shelter time compared
with `55995cbe`. The other 47 tied. These counts describe a selection
of builders. They cannot tell us how often a fight will leave a pilot,
suitable wood and two usable sites.

We then varied the rain and the timing. As in the [earlier comparison](#matched-visits),
a gain means more ticks dry and balanced on real support under a roof.
A flight can keep boots dry while costing shelter time. The rows below
count completed pairs. Some use the same starts, so read each row
separately. The last column counts every shower, including the
downpours.

| Compared with one step | Complete pairs | Gained | Tied | Lost | Showers with no wet ticks, before → after |
| --- | ---: | ---: | ---: | ---: | ---: |
| 05:53 and 12:32, five showers with varied waits | 119 | 105 | 4 | 10 | 130 → 258 of 595 |
| 05:53 and 12:32, one light shower | 30 | 16 | 2 | 12 | 0 → 16 of 30 |
| 20 fixed clocks, three heavy then two light | 20 | 3 | 15 | 2 | 35 → 34 of 100 |
| 18 running clocks, three heavy then two light | 18 | 4 | 13 | 1 | 35 → 39 of 90 |
| Ten storms on eight clocks | 24 | 6 | 17 | 1 | 69 → 85 of 240 |
| 12:58, six showers with fixed waits | 9 | 0 | 2 | 7 | 30 → 30 of 54 |
| 12:58, five showers with varied waits | 72 | 4 | 55 | 13 | 139 → 139 of 360 |

For the two starts where we saw both lifts, we drew 120 schedules of
five showers each. The earlier pilot left during the second shower in
one visit at 05:53. The new one finished all five. We set that pair
aside. In the other 119 pairs, total wet time fell from 4,913 to 2,583
seconds.

**Timing mattered.** When the pilot had finished both lifts before
the first shower, it gained shelter time in 83 of 86 pairs. In the 33
pairs where rain came sooner, it gained in 22.

### Losing both pieces

The last 24 schedules varied the rain amounts at random. The pilot
gained dry shelter time in 21 visits, tied in two and lost in one.
Total wet time fell from 960.20 to 491.75 seconds. The loss shows why
a second site alone cannot guarantee shelter.

At 12:32, start medium rain 772 ticks after delivery. Wait 4,389 ticks
after each drain and follow with heavy, heavy, light and medium rain.
The pilot is carrying the second piece when the first shower starts.
It lands on the lower shelf and gets wet for 10.20 seconds, down from
20.82 on the original step. The empty original step washes off its
ledge. That stops the second lift. The upper ledge has also flooded.
In the initial light rain it collected 20 cm on one side and 9 cm on
the other. This time the depths reached 1.91 m and 2.60 m. A 25 cm
step would flood on either side.

By the end of the third shower, both pieces are gone. With one step
the pilot had stayed on it long enough to move it after two floods.
Over all five showers the new pilot lost 22.57 seconds of dry shelter
time and spent 16.10 seconds longer wet.

### Other tradeoffs

In 26 of the 30 visits with one light shower, the pilot got less wet.
Total wet time dropped from 10.30 seconds to 2.08. The pilot also
spent 15.53 fewer seconds dry under cover across those visits.

The choice of landing also has a cost. Hold 17:58:50 with seed 6889.
The second downpour finds the pilot flying right with 43% charge. The
former controller turned left and reached the 7 with only 2% remaining.
It stayed dry. Allowing for the turn makes that flight too expensive.
The pilot lands on the 5 with 18% left and spends 18.32 seconds wet.
The estimate allows for the landing reserve. The pilot cannot predict
which roof will keep shedding water.

At 12:58 with 81 seconds between storms, the pilot still got wet for
13.35 seconds in the third downpour and stayed dry through all three
light showers. Across the nine visits with waits of 45, 56 and 81
seconds, the pilot stayed dry in all 30 light showers. Over the full
54 showers it spent 1.32 seconds less wet and 7.85 seconds less under
dry cover than at `55995cbe`.

Across the 72 schedules with varied waits at 12:58, the pilot lost
3.50 seconds of dry shelter time in total and spent 0.57 seconds
longer wet. All 144 light showers matched the previous wet counts
exactly, including the 139 that kept the pilot dry throughout.

<details>
<summary>How to repeat the two-site visits</summary>

For the 20 fixed and 18 running clocks, wait 81 seconds after the
first delivery and after every drain. Use the [earlier schedules](#matched-visits)
for the ten-storm visits and both series at 12:58.

For the first two rows use the starts from [the wood comparison](#did-the-wood-help).
For each set of five-shower visits, seed Python's `random.Random`
once. Do half the visits at 05:53 and the rest at 12:32. Draw
inclusive integers in sequence for the wait after delivery
(120–8,040 ticks) and the wait after each drain (900–5,940 ticks).
Repeat that gap for all four waits. Use L for light, M for medium
and H for heavy.

- For 36 visits, seed with 591382. Cycle through LLHHH, HHHLL, MLLMH,
  HMLLM, LMHML and LHMHL.
- For 24 visits, seed with 470361. Cycle through HMLHL, LHLMM, HHLHL
  and MHMLH.
- For 36 visits, seed with 6190171. Cycle through HLHLM, HMLML, MLLHM,
  LMMHH, HHMML and LMLHM.
- For the last 24, seed with 771425. After drawing the two waits for
  each visit, draw five amounts with `choice("LMH")`.
- For the single light shower, use each of 360, 510, 702, 772, 900,
  1,210, 1,380, 1,480, 1,675, 1,760, 1,900, 2,000, 2,460, 5,400 and
  7,000 ticks after delivery at each start.

</details>

### Can the pilot leave the first step unattended?

At 12:32 the pilot kept the first piece underfoot through the medium
and heavy showers in the one-step comparison. When it flew to the
upper shelf, the empty first piece washed off in both. That also
happened in the control with no second cut.

The next test is to keep the first step on its ledge while the pilot
is away. Try a second piece as a brace or [counterweight](spaceling-scavenging.md#can-a-second-piece-hold-the-roof-up).
Require the pilot to fetch it, place it, leave, then land on the
original wood after a downpour. Repeat without the brace. Check
support through the drain, dry time on return and whether the pilot
can still get a grip to make repairs.
