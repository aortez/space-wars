# From loose wood to shelter and ship recovery

A stranded spaceling in [Clock](../clock.md#stranded-spaceling) can
move a fallen log across the floor or [build a step](#a-step-above-the-rain)
where water collected during the last shower. It can [repair a lost
step](#repairing-a-lost-step) with the same piece or a fresh cut. It can
also [move a step that keeps flooding](spaceling-base.md),
[build a second refuge](spaceling-base.md#choosing-a-second-refuge)
and [brace the first step](spaceling-joinery.md). In
[Spaceling Lab](../spaceling-lab.md) the pilot can [find a counterweight](#finding-a-missing-counterweight)
and build shelter with the same grip. In
[Spacewars](#one-job-four-starts) the pilot can decide when to use it
to clear a path back aboard. All three use the same spaceling and hand.

This is the first step toward [#733](https://github.com/aortez/space-wars/issues/733),
part of [#728](https://github.com/aortez/space-wars/issues/728).

## What the hand can do

The [spaceling controller](../../crates/engine-rapier/src/spaceling/grip.rs)
can test a surface for reach, close on a point, sense the pull and let go.
The host supplies the eligible objects. A player and a decision routine
can both use this interface. Letting go leaves the object with its own
motion and all its existing connections.

With the hand free, a balanced spaceling can
[fit a cleat](spaceling-joinery.md#what-holds-the-weight) to a step
on a shared surface. The pilot stands on the cleat and reaches for
the edge of the step. The engine checks contact, relative motion and
reach in the suit's gravity frame. Clock chooses when to do the work.

The lab's log has the dimensions and mass of one bare, size-one evergreen
segment. The 150 kg segment weighs 2.7 kN under surface gravity. The hand
can exert 2.2 kN along each suit axis. Upright, it can raise an end and
slide the log. A bough with several connected segments and foliage may be
too much for one spaceling.

In a rotating-planet trial, the spaceling walked left for 21 ticks, waited
36, took the log, waited 40 and backed up at full input for 70 ticks. We
tried 40 start times, eight ticks apart beginning at tick 40. With the
stick in the path, the hand slipped in 18 attempts. With it moved clear,
the hand held through all 40. These were repeatable walks through one
layout. They suggest that the route matters even for a piece the
spaceling can move.

## First Clock delivery

At the end of a pause, the visitor looks for a single loose segment at
rest on the closed floor. It checks the hinges. A broken tip can still be
green, and a shed bough can still have several segments joined together.
It leaves larger pieces alone.

The visitor chooses the nearest clear landing, preferring a route toward
the middle of the room. A crossing beyond the pack's range needs a dry
stop along the way. The visitor lands there, recharges on the floor and
takes off again. It sets a goal four meters from the wood, lands two
meters from it and walks up to the exposed end. When it cannot fly a
piece away, it grips the log, backs up and slows down before opening
its hand. Either way, the piece must rest on the floor within 35 cm of
the goal for half a second after release. The visitor pauses, then tries
to fly away. Where the digits are too high it may need to walk instead.
Before a stroll it checks where the wood is now and turns away if its
path would take it through the delivery. In a portrait trial it once
pushed the piece 15 m back across the floor.

A floor delivery is a one-off job. A step can lead to more trips.
The pilot can [reconsider a pull](#when-the-first-pull-fails) once.
A knockdown, a new event during the pull or a lost grip in flight
ends the trip. A visitor fleeing a crow lets go before takeoff.
The piece stays where physics leaves it. In a test with a deliberately
broken tip, the visitor moved the 260 kg segment with its foliage still
attached.

![A stranded spaceling takes the end of a loose segment, backs up and leaves it on the floor](../screenshots/clock/tanks-1024x768-stranded-wood-zoom.png)

The close-up shows an earlier visit after two storms. Meltwater moves
the floor panels and changes which branches end up in the open.
To see a pull independently of the weather, use 1024×768, seed 9715,
steady lamps, automatic events off and the reading held at 12:28:50.
Preview Tanks. When the fight ends, preview Evergreen. Ten seconds
later, preview Falling. The trees have grown in and the bars knock
branches loose. The visitor pulled a 220 kg segment 3.925 m in this
replay. The client test `tanks_a_stranded_spaceling_hauls_wood_after_falling`
saves the strip when `SPACEWARS_TANKS_ARTIFACTS` names a directory.

### Cutting and flying a load

At Clock gravity, even a bare 150 kg log weighs 2.7 kN. The hand can
exert 2.2 kN. The pilot plans a lift only if the load's weight leaves
at least a third of that force for acceleration. A 75 kg piece qualifies.

The pilot checks for a free segment lying across a clear stretch of
floor with its bare end toward the hand. It needs three meters of headroom.
The cut takes one second within reach. An interruption leaves the log
whole. At completion, the midpoint becomes two cut faces. The tip keeps
its body, foliage and remaining mass. The bare half becomes a separate
`LooseWood` body. Both inherit the original spin and the velocity at
their own centers of mass.

The visitor checks its reach again and grips the new piece. The shared
`jetpack::Carry` controller waits for a steady stance and at least 70%
charge. It taps jump and coasts briefly so the wood can catch up before
the pack fires. It steers with walk and jump in the suit's gravity frame,
slows over the target and lets the boots take the landing. The hand
stays closed until touchdown. A slipping grip drops a moving body.

Run the same sequence at 20:10:50. The visitor cut 75 kg from a 210 kg
segment, flew the offcut 3.873 m and left it 13 cm short of the mark.
The 135 kg tip stayed behind. Set `SPACEWARS_TANKS_ARTIFACTS`
to a directory outside the checkout and run
`tanks_a_stranded_spaceling_flies_a_cut_piece_after_falling` for a
close-up.

On a tall face the pilot can run out of fuel hovering below the digits.
When every digit is out of reach, it can land on a vacant snow panel
and recharge. It follows the panel down as the drain opens. A duck
occupying the course rules out that landing. In the same short replay
at 9:16 and 21:12:50, the pilot landed during the grow-in and later
carried a 75 kg piece 3.89 m.

For a visit with meltwater, use 14:09:50. Let Evergreen finish, then
preview Snow twice and finally Falling. Wait 20 seconds after Evergreen
and after each storm. With both water profiles the pilot found a 170 kg
segment and flew a 75 kg piece about 3.88 m. It picked up wood on
opposite sides of the room in the two runs.

In Spacewars, the same controller flies the two-meter hatch
beam clear of the door on a rotating planet in
`carry_the_beam_away_from_the_hatch_on_a_rotating_planet`.

### When the first pull fails

In seven failed Clock pulls the hand slipped after 37 to 51 ticks.
The visitor had been waiting 90 ticks for lack of progress. In every
case the hand had already reported a stall at tick 32.

The shared [Haul controller](../../crates/engine-rapier/src/spaceling/grip/pull.rs)
slows the walk as the arm stretches after a stall. This lets a heavy
log catch up. On a rotating Spacewars planet the pilot can keep hold
of a rock this way even though the rock goes nowhere. The host still
checks whether the load is moving toward its goal.

If the exposed tip is lying flat and the route is open, the Clock
visitor can put the log down, step back in and cut the tip free.
If the hand slips first, the visitor waits for the hand to clear and
the log to rest on the floor for half a second. A log can roll up to a
meter in the meantime. The pilot checks the route and the exposed end
again. It can pull the whole log more gently or take the shorter tip
and leave the bare piece behind. The original mark and the 30-second
deadline still apply. A second failure ends the trip.

To replay these visits, use the ten-second grow-in above with a 9:16
display and seed 9715. Hold the clock at the indicated time.

| Reading | First pull | What reached the mark |
| --- | --- | --- |
| 16:06:50 | The hand reported a stall on an upright log. | The pilot slowed down and kept the whole 300 kg log in hand. |
| 20:08:50 | A 320 kg log was pinned under other wood. | The pilot released it before slipping, cut it and hauled the 245 kg tip. |
| 19:30:50 | A tilted log slipped and rolled upright. | A gentle second grip moved the whole 300 kg log. |
| 03:58:50 | The log slipped and rolled onto its side. | The tip was now accessible. The pilot cut it free and left a 75 kg piece on the floor. |

In all four visits we checked the wood's actual position every tenth
of a second from delivery until the visitor left, over 20 minutes
later. It stayed within 12 cm of the original mark.

We replayed 83 earlier visits and added 144 more, all with seed 9715.
For each hour `h` from 0 to 23 we set the minute to `(17 * h + 7) % 60`
and the second to 50. We ran the ten-second grow-in and the two-storm
sequence above at 9:16, 4:3 and 16:9, following active trips to completion.

The visitor kept all 59 earlier deliveries and recovered 19 of 20
failed pulls. Three loads came along after the pilot slowed down, one
needed a fresh grip and 15 needed a cut. At 10:57:50 in portrait
after two storms, even the shortened 495 kg tip stayed put. In 132
visits the pilot never chose a log. The other 16 trips originally
ended before pickup.

We then tried ten of the layouts with each of eight other seeds known
to leave a visitor behind. Across those 80 visits the pilot kept all
eight previous deliveries and recovered all 13 failed pulls. These
counts describe the replay sets. Several visits put the same branch
in nearly the same spot.

### Recharging on the way to the log

The hand needs to be on the pickup side when the pilot walks in. A
recharge stop can be on either side. When the next leg crosses the log,
the pilot checks for space at its usual cruising height of up to three
meters above the floor. If a trunk blocks a level crossing, it checks
one higher route, leaving room for a suit and its usual headroom.
It must have the charge for the extra climb and enough distance to
descend. If neither route clears the pile it stays at the stop.

Try 19:30:50 at 9:16 with seed 9715 again, this time with the two
storms. The log is 107 m away. The pilot lands with about 20% charge,
recharges, flies over the pile and lands beyond the tip. The first
pull stalls. Cutting the log frees the 245 kg tip. At 12:31:50 on
a 16:9 display with the ten-second grow-in, the crossing is blocked.

Six of the approaches in the two replay sets ended at a recharge stop
on the near side of the log. Two of those flights had room and both
led to deliveries. In the other four the visitor stayed put. Including
these trips, the pilot made 101 deliveries across the 307 visits, up
from 67.

## A step above the rain

A lit block makes a good roof until water runs off it. The pilot records
the highest water on each half of each covered ledge during a shower.
A new shower starts a fresh record. A digit change erases just that
digit's readings.

When looking for wood, the pilot favors a log it can turn into a step.
Both halves of the ledge must have reached 5 cm, enough to wet the boots.
The shallower half must have stayed below the height of the proposed
step. The pilot checks again at the log because the digits may still
have been moving when it set out. With no suitable job it keeps the
ordinary floor delivery.

The bare quarter of a size-one log weighs 37.5 kg. The pilot budgets
for that load, the climb, the crossing and a landing with charge to
spare. It starts with the cheapest clear route for that piece. A
[steadier ledge](#which-shelter-is-worth-another-visit) can justify a
small detour. The
[`Carry` controller](../../crates/engine-rapier/src/spaceling/jetpack/carry.rs)
waits for a nearly full pack, climbs beside the ledge and steers in
over the lip. On landing the pilot releases the wood. Once it has
rested on the ledge for half a second, the pilot taps jump and steers
onto it. Delivery takes another half second with the wood supporting
the pilot and the ledge supporting the wood.

The pilot waits up to 75 seconds for the next event. It can leave
early to put a second piece on another digit. The wood displaces
water in the ledge pool and deflects falling drops. It can still roll,
float and wash away. In heavy rain at 11:28:50 the pilot flew to another
digit. The step floated off the ledge and went down the floor drain.

### Does the step help?

Use seed 9715, Classic digits, 24-hour time and the Off event profile.
Hold the reading fixed. Preview Tanks, wait three seconds after it ends,
then preview Light Rain and let the room drain. Preview Evergreen for
ten seconds and start Falling. Let the visitor choose its own job.
At delivery, preview Light Rain again. The tests in
[`wood/step.rs`](../../scenarios/clock/src/stranded/tests/wood/step.rs)
also try a 20-second wait and a digit change in flight.

We tried all 24 hours at minutes 05, 10, 18, 28, 44 and 58, at second
50, on 4:3, 5:3 and 16:9 displays. Of 432 visits, nine left no pilot
and 345 had no trip within 4,000 ticks of starting Falling. There were
55 floor deliveries, 18 abandoned trips and five completed steps.
These are staged visits at one seed. They do not estimate how often
the events will line up in normal play.

For each step, we replayed the second shower with just the offcut moved
back to the floor after delivery. The table counts time with water from
the chosen ledge reaching 5 cm up the boots. It excludes airborne drops
and time away from that ledge.

| Reading | Display | Bare ledge | With step |
| --- | --- | ---: | ---: |
| 03:28:50 | 16:9 | 5.22 s | 0.32 s |
| 11:28:50 | 16:9 | 10.32 s | 0 s |
| 12:58:50 | 16:9 | 7.62 s | 0 s |
| 19:05:50 | 16:9 | 10.33 s | 0 s |
| 22:18:50 | 4:3 | 12.62 s | 0 s |

In all five runs with the wood in place, it supported the pilot through
the shower and drain. At 11:28:50 the pilot carried it 17.8 m up to the
bottom of the 2. On the chosen side the second shower peaked at 20 cm
without wood and 26 cm with it. The step raised both the water level
and the pilot. The boots gained enough height to stay clear.

### Can the pilot still build as the time changes?

Start at 03:28:00 on a 16:9 display and advance the reading every second
through the same sequence. The leading zero stays put. The pilot heads
for the log as the display changes to 03:30. The usual three-meter flight
strands the pilot against a four-meter trunk. The higher route clears it
by about 55 cm. By 03:30:12 the pilot is standing on the step.

For each row above, we tried the same hour and display starting in the
listed minute or one of the previous four minutes, every ten seconds.
Across those 150 advancing visits, 42 pilots tried a trip. Ten built
steps, 25 made floor deliveries and seven abandoned the attempt.
The wood supported the pilot through the next light shower and drain
on all ten steps. Eight kept the boots clear throughout. The other two
each let water reach them for one tick.

Timing matters. Delaying the second shower by 45 seconds kept the pilot
on 14 of 15 steps through the drain. In the remaining visit the clock
turned from 12:59 to 13:00, changing the digit under the pilot. It flew
to another ledge. With a full 75 seconds of quiet after delivery the
pilot had already started moving on by the time we requested rain.

### How much depends on the seed?

We replayed the 15 successful starts with the eight other seeds from
the earlier pull tests. Only two of those 120 visits produced steps.
Both kept the boots clear. To see them on a 16:9 display, advance from
12:54:20 with seed 6889 or hold 12:58:50 with seed 102139. At 11:28:50
with seed 16492 the pilot cut a wider log. The hand lost its 75 kg piece
during takeoff. A piece light enough to lift can still slip as it swings.

Across the three sets of staged visits, 154 pilots started a trip in
702 visits. Checking a higher route kept all 104 earlier deliveries
and recovered ten failures, five of them steps. The pilots used the
same jetpack, charge and controls. All 17 completed steps reduced time
with wet boots in the matched showers, from 131.47 seconds combined
on bare ledges to 0.35 seconds on the wood. On 14 steps the boots
stayed clear throughout.

### Back before 03:30

The pilot can leave a step on a digit and come back in the next storm.
The step starts loose. Once an offcut touches down on a perch, the
grove can supply the same square while the pilot is elsewhere, even
after the visit ends. The handoff happens before the physics step.
The wood keeps its position, velocity and buoyancy. It can bob above
the square, slide off an edge or fall when its cell moves or disappears.
Each new glyph has fresh surface identities, including where the same
pixels light up again.

The builder remembers each offcut and its last site. In rain, an
exposed pilot checks for a covered, reachable ledge away from crows.
It looks down at the wood to find a level top, checks for solid support
underneath and tests the water at boot height. During the flight it
keeps checking. A landing requires the suit to stand on that piece.
If the wood gets knocked away, the pilot can divert to another roof.

To see it, use the [same event sequence](#does-the-step-help) with
seed 9715 on a 16:9 display. Start at 03:24:00 and advance the reading
every second. Wait three minutes after delivery to start the second
light shower. The [return tests](../../scenarios/clock/src/stranded/tests/wood/step/reuse.rs)
run this visit and also interrupt the flight with a hit or a clock edit.

| Time | What to watch |
| --- | --- |
| 03:26:16 | The pilot stands on its step on the bottom row of the 2. |
| 03:27:31 | It leaves for the top of the digit. The wood stays behind. |
| 03:28:00 | The 7 changes to an 8. The step and the flag on the 2 stay put. |
| 03:29:16 | Rain starts. The pilot comes back from the far bank, about 48 m across the room. |
| 03:29:21 | It lands on the same piece with 28% charge. The boots stay dry. |
| 03:30:00 | The 2 becomes a 3. The bottom row still looks lit, but the original cell is gone. The wood falls. |
| 03:30:02 | The pilot lands under another roof on the 3. |

Before the builder could repair steps, we replayed the 17 builds above
with four delays before the second light shower. Six visits held
the reading fixed. Eleven advanced it every second. A return counts
once the same offcut supports the pilot again, even if the cell
disappears later in the shower.

| Delay after delivery | Returned, fixed reading (6) | Returned, running clock (11) | Cell replaced before rain | Beyond direct jetpack range |
| --- | ---: | ---: | ---: | ---: |
| 81 s | 6 | 10 | 1 | 0 |
| 3 min | 4 | 3 | 6 | 4 |
| 5 min | 4 | 2 | 8 | 3 |
| 10 min | 5 | 0 | 9 | 3 |

At 81 seconds the pilots had time to leave and land elsewhere. After
returning, 13 stayed dry and the other three spent 0.35 s combined with
wet boots. In heavy rain at the same delay, all 16 got wet and eight
moved to other ledges. Every pilot in these replays was standing when
the room finished draining.

We then left 45 seconds between each drain and the next shower. Seven
of the 17 pilots used the same piece in each of four light showers.
Five had a fixed reading. The two running clocks started at 03:28:00
and 03:28:10. Both pilots built on the leading zero. In the fourth
shower both spent about 11 seconds on the wood before runoff reached
their boots and they moved to another ledge.

In a separate run with heavy rain first, four of the 16 usable pieces
washed away. None of those pilots aimed for the missing wood when the
next light shower began.

### A spider at half past

Build the [11:28:50 step](#does-the-step-help) on a 16:9 display. Skip
the second shower. Let the pilot leave the step and land on top of
the 2. Set the reading to 11:29:52, preview Spider and advance the
reading every second. For comparison, repeat without the spider.

At 11:30 the original ledge disappears in both runs. Without the
spider the wood falls to the floor. During a visit the spider needs
solid cells to climb, so the bottom row of the new 3 catches the wood.
The pilot has still lost its old site.

In this replay the spider swung underneath the 3, climbed onto the
bottom row and walked across it. About 18 seconds after the change
its body touched the step and pushed it through the gap between cells.
The wood landed on the floor while the spider kept climbing.

### Repairing a lost step

Keep the [spider visit](#a-spider-at-half-past) running. At 11:30:34
the pilot leaves the top of the zero and flies down to the last place
it saw the step. From the floor it can see the wood about 1.7 m away.
It grips the same 37.5 kg piece, waits for the pack to charge and flies
it 17.8 m up to the new 3. By 11:30:45 it has jumped onto the step.
Start a light shower at 11:30:47. The step holds the pilot above the
runoff through the shower and drain.

The [builder](../../scenarios/clock/src/stranded/scavenging/repair.rs)
waits until the piece has cleared the cell. A bobbing step can still
settle back onto it. At the next quiet pause, the pilot checks for
a clear landing below. It uses the same
[search](../../crates/engine-rapier/src/spaceling/fetch.rs) as the
Lab counterweight task. It looks one cell either side of the
last sighting and can see a surface up to two meters away. Other solids
can hide the piece. Only a fresh sighting allows a pickup.

A changed digit can have a covered recess at the same grid position
with the same headroom. The pilot can try the old mark there. The
support is new and the previous digit's water readings are gone.
New measurements take precedence. The pilot budgets for the climb
and the approach around the lip, preferring its old site when two
routes cost the same. It can fly over the piece to get to the side
it needs for the lift.

A failed search can still lead to another cut. The first delivery's
checks for a loose log, a clear route and a useful step apply again.
Searching, recovering or replacing the wood and testing the step
share the same 30 seconds. There is no second search after a failure.

Even a successful flight can leave the wood tilted against the suit.
If it rolls underfoot, the pilot can regain its balance on the ledge
and try one more short jump. It checks for a level top within reach
and time to land and stand for half a second. Both jumps share the
original three seconds for the climb.

The [replacement test][repair] now holds 06:28:50 at 16:9 with seed
274165. Use the [first shower sequence](#does-the-step-help). Start
Falling half a second after delivery, before the pilot can cut a spare.
A quarter of a second later the test gives the falling wood a sideways
impulse of 0.9 kN·s to the left. The original piece lands over 12 m
from the site. The pilot looks for it, cuts a different log and carries
a 37.5 kg replacement to a ledge. The test supplies the impact. The
pilot chooses the search, log, cut and flight.

The earlier visits below predate [physical tank rounds](https://github.com/aortez/space-wars/pull/1083).
They used seed 9715 and the first shower sequence.

| Setup | What to watch |
| --- | --- |
| Start at 12:56:20 on a 16:9 display and advance every second. | At 13:00 the 2 becomes a 3. The pilot lands to the left of the wood, flies over it for a grip on the right and is back on it by 13:00:14. |
| Hold 22:18:50 on a 4:3 display. Start Falling again 81 seconds after delivery. | The first piece bounces over 10 m away. The pilot searches, cuts a quarter from a new log and carries the replacement up 28.6 m. The original stays on the floor. |
| Hold 19:05:50 on a 16:9 display. Start Falling again 81 seconds after delivery. | The recovered step rolls 41 cm to the right under the pilot. The pilot slips onto the ledge, jumps again and stays on the wood. |
| In the spider visit, start light rain at 11:30:33, before the pilot leaves to search. | The water takes the wood down the drain. The pilot searches after the storm and gives up when no suitable log remains. |

We watched each of the 17 builds for just over two minutes after
delivery with no further events. The pilots left all 16 intact steps
alone. The remaining step fell at 13:00 and the pilot recovered it.

We replayed each visit with Falling 81 seconds after delivery.
Eleven pilots recovered the original piece and one cut
a replacement. Four visits ended before a search. Falling interrupted
the repair already under way at 13:00.

Light rain followed 45 seconds after Falling began. All 12 repaired
steps supported their builders. Nine held through the shower and
drain. In three visits the hour changed during the shower. Those
pilots flew to another roof and later gave up on a second repair.
Ten pilots kept dry boots while on the wood. The other two spent
43 ticks combined with wet boots, about 0.72 seconds. These replays
start with known builds and measure what happens after a loss.

### How often does the repair help?

We repeated the [four delays](#back-before-0330) before light rain.
All six fixed clocks gave the same results as before. On the 11
running clocks we counted how often the original step actually
supported its builder during the shower.

| Delay after delivery | Before repairs | With repairs | Repairs finished before rain |
| --- | ---: | ---: | ---: |
| 81 s | 10 | 10 | 0 |
| 3 min | 3 | 6 | 2 |
| 5 min | 2 | 8 | 6 |
| 10 min | 0 | 4 | 6 |

For the five-minute example, start the [03:24:00 visit](#back-before-0330).
The wood falls at 03:30. By 03:30:15 the pilot is back on the same
piece. It stays dry through the shower starting at 03:31:16.

With a three-minute delay, one pilot was already on the wood when
rain interrupted the climb. The step had rolled 42 cm from the mark,
outside the 35 cm delivery tolerance. The trip reads `abandoned`.
The wood still kept the boots dry throughout that shower. With a
ten-minute delay, two pilots had repaired their steps and moved over
60 m away. Both used other shelter.

We also repeated the heavy shower followed by light rain, with
45 seconds between the drain and the next shower. The four pilots
whose steps washed away searched and stopped. No loose logs remained
in those visits. Eight pilots used their step in the light rain,
up from seven before repairs.

To see the extra return, start at 11:24:40 on a 16:9 display with
seed 9715 and advance every second. Start heavy rain 81 seconds
after delivery. The wood survives the flood. The change at 11:30
drops it to the floor. By 11:30:15 the pilot is standing on it again
on the new 3. Its boots stay dry through the entire light shower.

### Which shelter is worth another visit?

A step can miss the delivery mark and still keep the pilot dry.
The [shared spaceling history](../../crates/engine-rapier/src/spaceling/shelter.rs)
tracks one footing through successive storms. The host supplies actual
support and exposure. In [Clock](../../scenarios/clock/src/stranded/shelter.rs)
the footing identifies the cell, its surface and the particular piece of
wood, if any. A bare ledge can flood while the step above it stays dry.

Only a balanced visitor standing under cover earns credit. A continuous
second of dry boots while rain falls proves a site. Half a second of
wet boots, even during drainage, outweighs a dry start. Gaps in support
break a streak. Each storm can count against a site only once. A later
dry storm can restore its reputation.

For equal overhead gaps, the pilot prefers a proven roof to an untried one
and an untried roof to one where it got soaked. It will spend up to 6% of
a full charge beyond the flight to the nearest option. The pilot tries
its intact steps first. Away from home it prefers a direct flight and
a better record in rain. When those tie, the pilot can use its own
weight on a loose step if the other has a
[brace](spaceling-joinery.md#choosing-where-to-stand).
Then it favors the cheaper flight. After two bad showers on the wood,
it can choose a proven roof with the same or less headroom within
that allowance.
The pilot still checks support, clearance and remaining range.

When choosing where to lift a piece, the builder starts with routes
that leave enough charge to land. Within 6% of a full pack of the
cheapest lift, it favors steady locations, then wood that sheltered it,
then lower cost. The pilot counts a loss when it sets out to search
for a missing step on an unchanged ledge. It gives the ledge another
chance after the first loss. Two losses on a ledge or two changes of
the digit make it less attractive. A new glyph clears local losses,
water marks and shelter records. Only the count of changes to that
slot carries over.

#### Three visits to replay

Use the [first shower sequence](#does-the-step-help) at 16:9. The
[repair tests][repair] cover the first two visits. The
[return tests](../../scenarios/clock/src/stranded/tests/wood/step/reuse.rs)
cover the third.

- **A useful miss.** Start at 12:54:20 with seed 6889 and advance
  every second. Start light rain three minutes after delivery. Rain
  interrupts the climb at 13:00:17, with the piece 42 cm off its mark.
  The trip stays `abandoned`. Wait 81 seconds after the drain, then
  start light rain again. At 13:02:38 the pilot flies back to the wood.
  Wet time falls from 576 ticks on the bare alternative to 39 on the
  wood, or from 9.6 seconds to 0.65.
- **Two losses.** Start at 03:28:00 with seed 9715 and advance every
  second. Start Falling 81 seconds after delivery, repeat it 45 seconds
  later and start light rain after another 45 seconds. Both lifts cost
  an estimated 68% of a charge. On the original ledge the step rolled
  out from under the builder. Two cells to the left the same piece
  supported it with dry boots throughout all 3,575 ticks of rain and
  drainage. The same happened from 03:28:10.
- **An overwhelmed step.** Hold 19:05:50 with seed 9715. Start heavy
  rain 81 seconds after delivery. Repeat twice, each time waiting 81
  seconds after the previous storm drains. The pilot tries the wood
  twice and then chooses the roof it used before building. That roof
  also drips, so the pilot moves once more. Wet time in the third
  shower falls from 543 ticks to 30.

#### Does memory help without wood?

We skipped Evergreen and Falling. We started rain three seconds after
Tanks and waited 45 seconds after each drain before starting the next
shower. Of 144 matching starts, 13 had no visitor at the first shower
and 26 portrait pilots left in the rescue beam during it, the same
with and without memory. All 105 remaining visitors made the same
first choices. We counted the next two showers for each and
checked runoff at 5 cm up the boots on the occupied ledge.

| Three showers per visit | Later showers | Dry before | Dry with memory |
| --- | ---: | ---: | ---: |
| Fixed reading, three light | 152 | 62 | 74 |
| Running clock, heavy then medium then light | 58 | 17 | 22 |
| Total | 210 | 79 | 96 |

Across those 210 showers, 28 had fewer wet ticks and 16 had more.
Combined wet time fell from 1,230.4 to 1,111.6 seconds with four
extra flights. A roof that worked last time can still flood.

We then varied the order of three light, two medium and one heavy
shower with 45–75 seconds of quiet between storms. Half of the 48
starts used a running clock. We tried 4:3, 5:3 and 16:9. Eight starts
had no pilot. All 40 visitors finished all six showers. Of the 200
repeat showers, 58 stayed dry, up from 52. Wet time fell from 1,610
to 1,406 seconds. In 33 showers the pilot spent less time wet and
in 15 it spent more.

Across both sets the pilot stayed dry in 154 of 410 repeat showers,
up from 131. Of the 145 visitors, 41 spent less time wet, 17 spent
more and 87 saw no change. The pilots made eight extra flights.
Time under cover fell by 28 seconds in total while time with wet
boots fell by 323 seconds.

For a case where exploration hurt, hold 12:28:50 at 16:9 with seed
6889 and run the three light showers. Both sides of the 8 leak.
After a soaking on the left the pilot tries the right, then returns
to the left. Across those last two showers it spends 28.3 seconds
wet, up from 12.35 seconds when it always went left.

#### What happens with fresh seeds?

The earlier visits reused seeds that often leave a pilot behind.
With 576 new seeds, only 28 fights left a visitor at the first
shower. This check varied the initial wait from zero to 12 seconds,
mixed two light showers, one medium and one heavy, and used the
same range of quiet times as the six-shower visits.

All 28 visitors finished all four storms with and without memory.
Of 84 repeat showers, 30 stayed dry, up from 26. Wet time fell from
570 to 519 seconds. Six pilots spent less time wet, one spent more
and 21 saw no change. The weather is staged in all these checks.

#### When rain catches the pilot on approach

One of the longer visits exposed a landing problem. Hold 07:21:50
at 4:3 with seed 6889. After Tanks, wait three seconds and start
light rain. Wait 56 seconds after each drain and use heavy, medium,
light, medium and light rain in turn. The sixth shower catches the
pilot 20 cm above the floor with 52% charge. It cannot reverse the
descent and reach a roof. It used to hover until the beam took it.
Now it [checks for a dry panel](../../scenarios/clock/src/stranded/tests/jetpack.rs)
and lands on tick 7. The suit recharges from 50% to 79% on the panel.
The pilot flies 37 m across and 41 m up and reaches shelter on tick
400 with 3% left. The boots stay dry for the rest of the shower. If
a full charge would still leave every roof out of reach, the pilot
can still take the rescue beam.

### Can a second trip improve an intact step?

In the [12:58 visit](spaceling-base.md#the-1258-visit) the pilot
spends two storms on the same piece, then carries it along the bottom
of the 5. With light rain 4.2 seconds after Tanks, the pilot spends
13.35 seconds wet in the third downpour, down from 15.95. It stays
dry through all three later light showers.

### Can the pilot keep two shelters?

At [05:53 and 12:32](spaceling-base.md#choosing-a-second-refuge) the
pilot leaves the first step in place and makes a second one on another
digit. In [two successive light showers](spaceling-base.md#two-showers-two-landings)
the pilot uses both steps. A downpour can wash the empty first step
away. With enough room and wood, the pilot can fetch another block
and [fasten the first step](spaceling-joinery.md) before leaving it
to take the flood. The spare stays upstairs.

[repair]: ../../scenarios/clock/src/stranded/tests/wood/step/reuse/repair.rs

## When does a pile become shelter?

In [Rain Shelter](../spaceling-lab.md#rain-shelter), one spaceling can
push a 300 kg bough partway over a rock bank, let go, jump past it and
walk underneath. The grip moves one end. The rock carries the weight.
The only joint is the one already connecting the two segments.

In a repeated shower, the open tray caught 94 drops. The tray at the
bare bank caught 260, including runoff. With about half a meter of
overhang, the bank tray caught zero and the suit stayed dry through
the shower. Gently pulling the same bough back restored all 260 drops.

We varied the push from 20 to 56 ticks and the delay from jumping to
walking right from 3 to 23 ticks at 60 Hz. With the grip settled, all
21 jump timings worked for pushes of 23 through 35 ticks. Three roofs
with 31, 46 and 58 cm of overhang kept the suit dry for 36 more showers.
The spaceling could walk out of each one.

A longer push can tip the bough as the spaceling crosses. One fallen
bough kept the tray dry but left no room to stand over it. The visitor
got wet. A Clock visitor looking for shelter needs to check room to
stand and a route in and out, then see what reaches the suit. A ledge
that already supports the wood is worth trying before adding a fastening.

![A bough tipped on end blocks the bank tray while rain hits the spaceling beside it](../screenshots/spaceling-lab/blocked-bank.png)

## When should the pilot move the wood?

The [Lab builder](../spaceling-lab.md#watch-the-builder) knows the shape
of this bank and which two segments make up its bough. It checks for an
upright route out and samples rain on the stationary suit. It can walk,
jump and grip. The same bough serves as a step on the climb back and
as the roof once the pilot has pushed it out over the edge.

We tried four starting conditions at half-second intervals through
the same ten-second weather cycle. At the bare bank and under a 22 cm
overhang the pilot got wet. It moved the wood once in all 40 visits.
Under 27 cm or 52 cm of cover it left the wood alone in all 40 visits.
The 27 cm roof let four drops through to the tray while the suit stayed
dry. Every visit ended with a dry standing test.

In a separate test we gave the wood a shove back along the ledge after
the pilot had confirmed the roof. Rain reached the suit again. The
pilot came out, gripped the same end and restored cover.

## Can a second piece hold the roof up?

In [Counterweight](../spaceling-lab.md#counterweight) a rock step puts
the pilot's feet 79 cm beyond the lip. The planet lab's 1.6 m branch
weighs 60 kg. At 80 cm of overhang its center reaches the lip. A 75 kg
half log on the rear can hold the branch down while it projects farther.
The two pieces remain loose. We keep these bodies awake because the
solver could put the branch to sleep partway through a slow tip.

We used the hand to push the half log off a shelf and onto the branch.
Friction carried the branch forward. After a 32-tick push at 60 Hz,
the branch center was 14 cm beyond the lip and the combined center
was 22 cm inside it. We jumped past the end and walked back to the step.

| Roof | Overhang | Bank tray in one shower | Time with water on the standing suit |
| --- | ---: | ---: | ---: |
| Branch as found | 76 cm | 357 drops | 1.98 s |
| Branch with half log | 94 cm | 3 drops | 0 s |

Pushes of 30, 31 and 32 ticks all kept the pilot dry for three more
showers with room to walk out. In a separate visit we pulled the log
back after the 32-tick push. The branch fell across the standing spot.
The tray stayed dry, but a spaceling could no longer fit.

The builder knows the step, the lip and the length of the branch. It
checks whether the branch can reach far enough on its own, pushes by
watching the tip and checks contact and balance after release. We started it at
half-second intervals throughout the ten-second cycle. All 20 visits
ended with a dry standing test.

A shorter push revealed a second solution. After 28 or 29 ticks the log
leaned against the suit. When the pilot moved away, the log settled
between the shelf and the rear corner of the branch. Both contact normals
pointed up, with horizontal components in opposite directions. The
builder now recognizes this brace once the pilot is clear and the pieces
come to rest. It still aims for a flat counterweight when starting fresh.

In a longer manual test, each push from 28 through 33 ticks kept the suit
dry for 36 showers. A 34-tick push tipped the roof. The pilot still
cannot recover wood from below a collapsed roof.

A roof that intercepts rain might collect snow, float away in a flood,
or trap the builder. Judge each event by what reaches the spaceling and
whether it still has a way out. Before adding more building actions,
look for a case where shelter actually changes the outcome.

### Building from loose timber

In [Build a Shelter](../spaceling-lab.md#build-a-shelter) the pilot
starts with two half logs and a branch on level ground. It raises a
wall, draws the branch across the top, pins it from underneath and
walks out and back in. The [Clock rain trials](spaceling-canopy.md#three-pins)
compare the same build with the pins removed and follow the escape
when the roof gives way. The running Clock visitor uses the same
joint on its [higher step](spaceling-freight.md#pinning-the-higher-tread).

In [Raised floor](../spaceling-lab.md#raised-floor) the pilot makes
another trip between raising the wall and lifting the roof. It
pushes a thin board into place, pins it down and leaves a gap at
the wall. The [paired showers](spaceling-canopy.md#raised-floor)
measure wet boots, falling drops and overhead contact separately.

## Can the pilot move it?

A peak force reading can mean the hand just took up the weight of a
movable branch. To judge a pull, the [shared hand](../../crates/engine-rapier/src/spaceling/grip/pull.rs)
tracks the load's center of mass along the requested walk direction in the
frame of the pilot's support. A planet can spin under the camera all day
without earning any progress.

| Reading | What the pilot knows |
| --- | --- |
| Holding | The hand is closed and the pilot is at rest or has stopped walking. |
| Pulling | The pilot has started walking and is still measuring travel. |
| Load moving | The piece has advanced about one suit width (30 cm), less at a gentle walk. |
| Load stalled | The pilot has footing but the piece is making too little headway. |
| Find footing | The pilot has lost support long enough to interrupt the measurement. |

A pull that covers less than half the target distance in half a second
stalls. A pull between half and full distance gets up to a second to
reach the target.
The hand keeps measuring after either result. Stopping, changing direction
or stepping onto another body starts a fresh measurement. If the hand
opens involuntarily, it reports a slip, knockdown or missing object for
one simulated second. None of these readings tells the pilot that a job
is finished. Check the entrance, the roof or the route again.

In Spacewars, `SurfaceSortieObservation` and `PilotObservationV1` expose
the same optional `hand` reading. A reachable object has an ID and a
visible contact point. A hold also reports the side of the suit, force
in kN and recent motion. A missed press never catches a later arrival.
A loose cell can settle into the planet during a pull, removing the joint.

## Clearing a hatch in Spacewars

[Space-Wars Grip](../spacewars-terrain.md#clear-a-blocked-hatch) places a
2 m beam at a ship's near boarding site. The far side stays open. Only
the practice setup supplies the beam. The normal boarding check still
requires an open entrance within 3 m, balance and a settled ship.

We placed the same beam on generated match planets for seeds 1 through
256. The same 233 had a settled ship and a persistent obstruction on both
approaches. On one run a script stopped the pilot as soon as it could
reach the beam. On the other it walked until the contact point was
within 50 cm of the suit's center, as in the exercise. At each distance
all four attempts tried boarding on the same tick.

| Attempt | Boarded from first reach | Boarded from closer up |
| --- | ---: | ---: |
| Grip, pull, release and return if needed | 231 of 233 | 231 of 233 |
| Grip and release without walking | 199 of 233 | 17 of 233 |
| Walk with the hand open | 1 of 233 | 1 of 233 |
| Wait at the starting point | 2 of 233 | 4 of 233 |

The ship checks three places to stand on each side. Just closing the hand
at full reach shifted the beam by a median of 21 cm, often freeing the
first spot. From closer up the median was 6 cm. A deliberate pull moved
the beam about 1.3 m from either stance.

On both approaches one entrance opened even though the hand missed.
Of the 232 actual grips, 230 ended in boarding and liftoff. In one failure
the returning pilot pushed the beam back across the entrance. In the
other the ship had yet to settle. A script supplied all the controls
in these early trials.

Boarding opens the pilot's hand. A second script checked for a chance
to board during the pull and took it immediately, keeping the beam out
of the way. We tried the closer approach on fresh planets, seeds 257
through 512. The simulation ran at 60 Hz throughout.

| Checks per second during the pull | Walk input | Boarded and lifted off |
| ---: | ---: | ---: |
| 10 | Half | 243 of 244 |
| 5 | Half | 183 of 244 |
| 5 | Quarter | 243 of 244 |

The slower checks let the pilot walk past the opening. Pulling more
gently gave it time to stop. In the failed run at ten checks per second,
the hand reported a stall. After the pilot let go, the beam continued
to slide. Checking again a tenth of a second after the failed attempt
found room to board.

With a freshly loosened one-tonne cell instead, the pilot caught 189 of
192 pieces across 96 seeds with round and angular grains. Only two pulls
registered progress. One piece rolled back and the other slipped from
the hand. A better route or a different grip is worth trying before
deciding a task needs a tool.

## One job, four starts

[Space-Wars Return](../spacewars-terrain.md#watch-a-pilot-find-a-way-back)
gives the ordinary ship recovery task a pilot on foot. Only the setup and
the captions know which trial is running. The pilot sees the same hand,
balance, ship and boarding observations as in a match. It gets no list of
pieces or weights.

* If the ship is ready, board. Leave the loose log where it is.
* At a blocked door, try pulling a reachable object between the suit and
  the door. Board as soon as there is room, even during the pull.
* A stalled load may coast after release. Check again, then turn around.
  If a different piece is in reach, try to make one suit width of room.
  Return to the original piece by its identity. If it is gone, stop.
* If the attempt fails, use the existing ground and jetpack route search
  for a clear entrance. A fallen pilot gets up and checks again.

The [shared controller](../../crates/engine-rapier/src/spaceling/clearance.rs)
can walk and press the grip button. It knows which piece it started with
and can interrupt that job once for another piece. Its caller supplies a
direction, a position along the moving ground and a test for success.
[Spacewars](../../crates/spacewars-ai/src/ground_task/hatch.rs) checks
where a pilot can stand. A test in Spaceling Lab asks the same controller
to clear 60 cm with a branch and with a log on the rotating planet.

On seed 42 the pilot caught the beam, the log and the beam again. We
[replayed the same walk](../../crates/spacewars-ai/src/ground_task/hatch/tests.rs)
with just the second grip and release omitted. The entrance was still
blocked when the pilot would have boarded. This held in both the
single-player exercise and a two-player material match.

### When does a pull pay off?

After trying the timing on seeds 1 through 96 and 257 through 512, we
kept it fixed for 256 new match planets, seeds 513 through 768. Each got
four starts with the second player idle. The setup could establish the
requested doorway and hand conditions in 983 of 1,024 starts. We ran each
of those twice. In the comparison run we hid only the hand reading from
the pilot. Both runs used the same physics and route search.

We counted a liftoff when the pilot boarded and the ship climbed 8 m
under its own thrust. We stopped on a blocked task, a decision to give
up the ship or after 100 seconds. Times are medians to board in the
starts where **both** pilots lifted off, in seconds of simulation time.

| Start | Liftoffs with hand | Liftoffs by navigation alone | Time with hand (s) | Time by navigation alone (s) |
| --- | ---: | ---: | ---: | ---: |
| Open, with a loose log | 248 of 248 | 248 of 248 | 0.02 | 0.02 |
| Single beam | 241 of 241 | 235 of 241 | 0.52 | 8.48 |
| Beam and log | 239 of 246 | 176 of 246 | 0.93 | 9.50 |
| Two-tonne rock | 240 of 248 | 241 of 248 | 10.30 | 8.48 |

The pilot lifted off 968 times with the hand and 900 times with
navigation alone. Trying a pull rescued 80 starts and lost 12, six each
with the two pieces and the rock. Three starts defeated both pilots.

The largest gain came from the beam and log. Slopes often left enough
room to pull the beam directly. In 38 starts the pilot took hold of the
log too. It returned to the original beam 20 times and lifted off in
all 20. In the seven failures with two pieces it never got that second
grip on the beam. With rock the attempt usually just delayed the flight
to the other side. The pilot crossed by jetpack on 230 of its 240
successful rock starts.

## Finding a missing counterweight

In [Missing Counterweight](../spaceling-lab.md#missing-counterweight)
the pilot starts without a weight at the lip of the shelf. The builder
knows the work site, the limits of the bank and which branch forms the
roof. It has to find a separate piece of wood that it can move.

The [shared hand](../../crates/engine-rapier/src/spaceling/grip.rs)
can reach 65 cm. A separate scan looks up to 2 m from eye level in both
directions. It casts a ray toward the nearest surface of each candidate.
A wall still blocks the ray when the host excludes the wall from the
list of useful materials. The scan returns a visible point and an
identity for each piece, even when several faces of a fragment are in
view. Mass and the name of the wood are for the viewer.

The [retrieval task](../../crates/engine-rapier/src/spaceling/fetch.rs)
remembers up to four pieces for one job. It stores positions along the
ground so the memory can move with a planet. It tries the nearest piece,
walks to the last sighting and checks the identity again with the hand.
When a pull stalls, the pilot checks for an obstruction behind it.
If the path is clear, the detour fails, or the load slips or disappears,
the pilot can try another piece. With nothing in view or memory, it
searches to one end of the stretch and back. The task can walk, jump
and press grip. Its caller takes over with the piece still in hand.

In the first visit the pilot saw both the 987 kg trunk and the 75 kg
half log. It tried the nearer trunk and the hand reported a stall. By
then the log was out of sight. The pilot went back for it. In the second
visit both pieces started out of sight. The pilot found the log and
dragged it back more than 1.8 m. To get behind the log it put it down
and jumped over it. The [builder](../../scenarios/spaceling-lab/src/shelter/builder/supply.rs)
can then nudge the wood toward the lip, step back and grip it again
for the final push.

### Did the hand make the difference?

We [replayed each visit](../../scenarios/spaceling-lab/src/shelter/tests/scavenge.rs)
with the builder off. Repeating its walk, jump and grip inputs reproduced
the suit and wood motion every tick. We also tried just the walks and
jumps. These readings cover the last complete shower of each visit.
The open gauge caught 94 drops in all four runs.

| Starting position | Grip | Bank gauge | Standing space | Suit |
| --- | --- | ---: | --- | --- |
| Between both pieces | Yes | 0 drops | Clear | Dry |
| Between both pieces | No | 23 drops | Clear | Wet |
| Beside the shelf | Yes | 0 drops | Clear | Dry |
| Beside the shelf | No | 344 drops | Blocked | Wet |

In the first walk without a grip, the pilot's body still pushed the log
onto the branch. The branch center reached only 4 cm past the lip and
the roof leaked. In the second walk the log stayed behind and the branch
fell into the standing space. With the hand, both visits left the log
braced and the branch center about 20 cm past the lip.

We also tried 300 starts that varied the pilot, trunk, log and shower
timing together. Half put the pilot between the pieces and half started
it beyond sight of the log. In 99 starts the pilot stalled on the trunk
before trying the half log. All 300 ended with a dry standing test.
These visits used the same bank geometry, weather and two sizes of wood.

### Returning to the same log

In the third search the pilot pulls the 75 kg half log about 1.8 m
before backing into a 307 kg trunk. The pilot lets go of the log, turns
and pushes the trunk. It rolls into a notch in the bank. The pilot
returns to the half log and drags it across, with the trunk supporting
its feet. The half log ends up supporting the roof.

The [clearance controller](../../crates/engine-rapier/src/spaceling/clearance.rs)
also handles the blocked hatch in Spacewars. During a fetch it gets one
attempt per load. A stalled backward pull prompts a scan for another
piece within reach and one suit width ahead in the direction of travel.
A piece that was too heavy to haul can still yield to a shove. The hand
has to confirm the same obstruction after turning. If it rolled clear,
the pilot skips the shove. Otherwise the pilot follows the face it caught,
since that face can swing clear while the trunk's center barely moves.

If the end moves a little and then jams close to the suit, the pilot
can give it one short lift. It holds on and taps jump for two ticks
at 60 Hz, letting go once the end moves a suit width. The lift times
out after half a second. A piece that never budged gets no lift.

The retrieval task remembers the original piece and where it was set
down. It checks the grip again and eases into a second pull using the
same pace control as a Clock pilot recovering a load. If the piece is
gone or the pull stalls again, the search can try another load. The
pilot gets no information about the notch or where the trunk will settle.

Replaying every walk, jump and grip with the builder off reproduced the
motion of the suit and all three pieces every tick. We then omitted just
the two button presses that catch and release the trunk. The pilot's
body still pushed the trunk into the notch. The difference was where
the pilot stopped. At 6.1 seconds the replayed pilot was about 56 cm
farther forward, with the half log nearly a meter away. The returning
hand missed it. In the last ten seconds the replayed suit got wet for
2.83 seconds while the builder stayed dry.

We varied the starting positions of the pilot and both loose pieces by
up to 15 cm each. Two grids at three shower timings gave 747 distinct
starts. Another 400 used millimeter offsets and varied the start tick
throughout the shower cycle. All 1,147 ended with the pilot dry under
the branch and able to walk out. In the last full cycle the bank gauge
caught zero drops and the open gauge caught 94. In 17 starts the trunk
rolled clear on its own. In the other 1,130 the pilot pushed it, and
omitting just that grip left the suit wet every time. The notch and
wood sizes stayed fixed throughout.

### Will it work on a moving planet?

A [Spacewars match test](../../scenarios/spacewars/src/surface_sortie/tests/hand.rs)
uses the same task on the seed 42 planet. The pilot walks beyond sight
of the beam blocking the hatch. The caller gives it a stretch of ground
to search and a delivery point beside the pilot. The pilot finds the
beam, brings it back more than 1.4 m along the moving surface and boards.
Replaying the walk without a grip leaves the hatch blocked.

In a second test the pilot already holds the beam. Its target is half
a meter along the turning ground, with 6 cm of tolerance on approach.
A short log jams the pilot against the beam. The test starts the pull
immediately, after two ticks and after one second. In some starts the
pilot can set the beam down, push the log away and resume the pull.
If the end catches during the push, the pilot hops, lifting one end,
and releases it in midair. Both maneuvers must occur across the three
starts. Each time the pilot must recover the same beam, reach the
target, release it, step back into range and board. Keeping every walk,
jump and beam grip but skipping the short log leaves the nearest hatch
blocked in all three starts.

We tried every delay from zero to three seconds at 60 Hz on that planet.
With the shove alone the pilot boarded in 43 of 181 starts. Adding the
lift brought that to 154. Easing into the second pull brought it to all
181, with a jump in 138. In one replay, at a delay of 119 ticks, the
hatch also cleared without gripping the short log.

The same binary on Ubuntu 24.04 boarded in 180 of 181 starts. At
173 ticks the short log left reach when the pilot turned. At 129 ticks
the hatch also cleared in the comparison. The two-tick start needed a
lift on the development system and a shove on Ubuntu 24.04. Both pilots
boarded. The exact tick when the log catches depends on the math library.

We also tried seeds 0 through 31 with no delay. Two could not place the
trial. Ten of the other 30 pulls stalled. Across all 30 the pilot reached
the delivery target 28 times and boarded 23 times. In four of the five
deliveries that ended on foot the nearest hatch was still blocked.

On seed 25 the hatch was clear but the pilot stopped 1.3 mm outside
boarding range. Another second of walking left it just as far away.
A small hop onto the beam brought it inside 3 m, but boarding requires
support from the planet. In a separate replay a jump over the beam
landed the pilot on solid ground and it boarded. A caller can use the
reported hatch, distance and support to choose its next move after a
delivery.

Regular matches keep their existing boarding behavior. Clock keeps
its fallen-wood routine.

## Starting over in Spacewars

Try the same trip with a pilot stranded near a damaged outpost. The pilot
might brace a ramp with debris or haul material to a repair site. Keep the
hand and the world scale the same. The scenario decides what a repair
requires and how a delivered piece enters the base's stores. If a future
recipe consumes a piece, remove it from the world exactly once. A beam
still supporting a roof cannot also be spent on a repair.
