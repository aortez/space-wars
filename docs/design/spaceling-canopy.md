# Building a walk-in shelter

The running Clock examples in this report used earlier tank
physics. The [current setups](spaceling-visits.md) exercise the
same tools and water with a different opening.

The pilot builds a [wall and roof](#three-pins) from loose timber,
then tests the opening in both directions. Adding a [raised floor](#raised-floor)
keeps the pilot above more of the runoff. It can still leave if
the roof starts to give way, even on a [short ledge](#a-short-ledge).

In [Spliced roof](../spaceling-lab.md#spliced-roof) the pilot
[makes its own roof](#a-roof-from-three-cuts) from a single half log.
The Lab supplies the wall blocks and floorboard. In the Clock we
first tested cutting the boards at a visitor's workshop and weathering
storms on a short ledge as separate jobs. In a [running Clock visit](spaceling-house.md)
the pilot now gathers the wall blocks too, builds on the bank and
comes back after a flood. In [High ground](../spaceling-lab.md#high-ground)
it tries two separate boards on high rails. The same pilot can
[use live branches](spaceling-loft.md) in the Clock.

## The first balanced roof

The pilot can pull a roof into place, let go, walk underneath and
jump back out. This is a [scripted Clock test](../../scenarios/clock/src/rain/wood/canopy.rs).
The test supplies the timber and directs the pilot. The first trial
uses two banks. A [second version](#five-loose-pieces-on-one-ledge)
stands on flat ground.
The hand, walk, jump, contacts, timber and rain use the game systems.
In a running visit the pilot can also [build and climb two steps](spaceling-freight.md#the-first-splash).
It still looks for a lit digit overhead when the bank floods.

## Make room for the suit

The [Lab counterweight](spaceling-scavenging.md#can-a-second-piece-hold-the-roof-up)
suggested trying a shorter piece of workshop timber. A plank 50 cm
long and 20 cm thick weighs 30 kg. The pilot needs at least 30 cm of
overhang to cover the width of the suit. By then the plank's centre
is beyond the bank.

1. Leave a 70 cm gap between two banks, 1.10 m high on the left and
   60 cm high on the right. Start the pilot on the right bank.
2. Rest the plank on the left bank with 20 cm projecting into the
   gap. Put a 75 kg half log on top, centred 20 cm behind the centre
   of the plank. Nothing pins either piece.
3. Walk to the edge. Reach left and pull the plank by its end.
   Release when the leading edge would reach 34 cm at its current
   speed in the next 50 milliseconds. The overhang settles at 33 cm.
4. Walk off the right bank into the opening. Move left under the
   plank. To leave, walk to the middle of the remaining opening,
   jump and walk back onto the right bank.

Without the counterweight the plank tumbles into the gap. With it,
both contacts hold through the entry, spray and exit. Moving the
whole stack by a centimetre at a time gave a useful range. Of 20
initial overhangs from 10 through 29 cm, all 12 from 18 through
29 cm completed the sequence. The shorter eight failed. These are
the limits observed with this grip and release rule on these banks.

## What reaches the pilot?

**Falling drops.** Sweep 120 one-millilitre drops across the same
24 cm span over the shoulders, once in the open and once under the
plank. Count a tick if any falling parcel centre lies inside the
suit collider. The same parcel can count on successive ticks. In
three seconds at 60 Hz the exposed suit registered 124 ticks of
contact. Under the roof it registered zero. The pilot stayed within
2 cm of the target in each case. The water budget balances across
the pools, parcels and drain.

**Runoff.** Add a loose 50 cm board the thickness of the workshop
cleat (12.5 cm) on the ground, 1 cm from the left bank. This leaves
7.5 cm of nominal clearance above the helmet. The pilot steps onto
the board. Measure water 5 cm up the suit and check the identity of
the support every tick.

For the comparison use the highest enabled digit pool on the 4∶3
face at 12:38 in 24-hour time. The left lip is 20 cm left of the
first column boundary. Use the same seeds 1 through 24 in each of
the four arrangements at each rain setting. Start rain once the
pilot is inside. Count the 20 seconds of rainfall. The pilot stands
still throughout so swimming or a retreat cannot hide a flood.
Timber displaces water and feels buoyancy. The extra banks are
solid to the pilot and wood. The water uses the original digit basin,
so this test cannot predict drainage around a real wall.

| Mean time with wet boots per shower | Open | Floor | Roof | Roof and floor |
| --- | ---: | ---: | ---: | ---: |
| Light | 10.30 s | 2.64 s | 9.48 s | 3.04 s |
| Medium | 17.00 s | 15.77 s | 17.02 s | 15.90 s |
| Heavy | 17.64 s | 16.96 s | 17.55 s | 16.88 s |

The floor stayed under the pilot in every shower. In light rain,
adding the floor under the roof saved boot time in all 24 trials.
The floor alone had the driest boots on average. It also put the
suit in contact with falling water for 1.36 seconds per shower.
Adding the roof cut that to 0.13 seconds. Counting the union of the
two kinds of exposure, the floor alone averaged 3.99 wet seconds,
both pieces of cover 3.17. Only seven of those 24 combined trials
kept all falling parcels off the suit. The directed spray tests one
path through the opening.

The roof plank stayed within 3 cm of its position after the pull
in every light shower. It moved beyond that distance in every
medium and heavy shower. With a floor, the plank contacted the suit
from above in 15 of 24 medium showers and 12 of 24 heavy ones.
That led to the [exit test](#when-to-leave) with a fastened wall.

## Five loose pieces on one ledge

A Clock [digit cell](../../scenarios/clock/src/layout.rs) has a
4 m side. Finding two fixed banks 70 cm apart on that grid is a
problem. Instead, put the whole shelter on one flat surface. The
test supplies 330 kg of timber, already stacked.

- Stack two 50 cm blocks for a 1 m wall. Lay the plank and
  counterweight across its top as before.
- Put a fourth block 68 cm from the wall. Stand the pilot on it.
  Walk to the edge and pull until the leading edge is projected
  to reach 35 cm. This leaves a little over 30 cm to enter.
- Step through, face the spray and jump back onto the block.
  Check all five supports and that no joints remain after release.

This worked with initial overhangs of 15 through 29 cm in 1 cm steps.
The four shorter cases down to 11 cm failed. The geometry came from
trying different gaps, stances and release distances. With 20 cm of
initial overhang the roof settled at 33.6 cm and the suit registered
zero contacts during the spray. The opening leaves only about 10 cm
of headroom. The raised floor from the first test would not fit.

With the same 24 seeds, the wall, roof and weight kept all their
vertical contacts throughout 18 light showers. In 14 the outer edge
also stayed beyond the pilot's shoulder without timber pressing down
on the pilot. The pilot's boots were wet for 8.88 seconds on average.
All 48 stronger showers interrupted at least one contact in the stack.
The test shows what a pilot can do with timber in reach. The next
trial uses fewer pieces and lets the pilot put them together.

## Three pins

The fourth [Spaceling Lab trial](../spaceling-lab.md#build-a-shelter)
starts with the three pieces lying separately on flat ground. The
[builder](../../crates/engine-rapier/src/spaceling/shelter/build.rs)
knows which pieces to use. It has to carry them, line them up and
reach each joint. Replaying just its walk, jump, grip and fastening
inputs in a second Lab gives identical suit and timber motions and
hand positions over 1,800 ticks.

The two half logs weigh 75 kg apiece. The pilot pegs one to the
floor, jumps past the other and lifts it with the jetpack. A short
step toward the load keeps the suit upright as the grip takes the
weight. The second block can roll after release. The pilot waits for
it to settle and, if necessary, hops across the wall to push it back
from the other side. The second pin joins the two logs.

A 1.6 m branch weighs 60 kg. The pilot lifts it by one end, damps the
swing by moving with the load, then brakes above the wall. Pulling
back too soon can drive the far end into the wall hard enough to
break a joint. The pilot walks underneath, fits the third pin and
checks the opening by walking out and back in.

Each [fit](../../crates/engine-rapier/src/spaceling/joinery/stack.rs)
requires an empty hand, a reachable face, steady footing and real
bearing contact. The upper timber needs a full pin width of overlap
on either side of its center. A lost contact or an interrupted
second of work cancels the fit. The wood keeps its pose. A live
connection takes over from the contact and the material can fail.

### How much room does the builder need?

In isolated physics trials, the second block started 1.25 to 2.45 m
from the base. The branch started 1.65 to 2.85 m from it on the
other side. Crossing both distances in 10 cm steps in both directions
gave 338 builds per setup. We also sampled 500 more pairs per setup.
We tried a Lab floor, a higher Clock test floor with greater friction
and the blocks turned a quarter turn, and the Lab floor without tree
drag. All 2,514 builds finished with the pilot inside, all three joints
intact and no knockdown. These trials keep a level floor, full initial
charge, clear approaches and the same wood sizes. They do not test
finding stock, choosing a site or working around other objects.

### A moving work site

The suit and its jetpack use the ground as their reference. Damping
on the wood acts in the world frame. On a moving floor a 1.6 m
branch can trail far enough behind the pilot to catch the edge of
the wall. Pulling back then overloads the hand or breaks the wall.

The [pilot](../../crates/engine-rapier/src/spaceling/shelter/build/flight.rs)
estimates how far the timber trails the hand from its length, damping
and the motion of the floor along the job. When drag would pull the
branch short, it leads the wall by the estimated offset of the tip.
It also steps farther into the first lift and releases the block a
little farther back. The pilot still needs to catch the load, carry
it and make contact before it can join the pieces.

After two sets of development trials, we replayed 2,400 fresh layouts
with the original builder (`92c4f266`) and with this correction. We
varied gravity direction, location, friction, pickup distances, which
side the pilot started on and floor velocity up to 3 m/s in either
direction. A build counted when the pilot returned inside and stayed
there with all three joints intact and no knockdown for another
7.5 seconds.

| Moving floor | Original | With drag correction |
| --- | ---: | ---: |
| Up to 3 m/s | 1,337 of 2,400 | 2,399 of 2,400 |
| Up to 4 m/s in a separate sample | 140 of 300 | 285 of 300 |
| Up to 3 m/s without timber drag | 250 of 250 | 250 of 250 |

Every successful original build still finished. In the one miss in
the first row, the pilot tipped too far during the block lift and
let go. The [regression test](../../crates/engine-rapier/src/spaceling/tests/stack.rs)
covers both directions of travel. In all these tests the floor stays
level relative to gravity and moves at constant velocity. Curved
ground, rotation during flight and Spacewars site selection remain
open.

### What did the pins buy?

The [Clock test](../../scenarios/clock/src/rain/wood/canopy/construction.rs)
runs the same builder. It uses the top basin at 12:38 on a 4:3 face,
a flat support and Clock buoyancy on the wood. Once the roof is pinned,
there is no longer a collision between the wall and roof. Following the
live joints down to a support lets it intercept drops. Before that
change the 120-drop spray touched the suit on 124 ticks. Afterward
it touched the suit on zero ticks.

For each of seeds 1 through 24, replay the build and leave the pilot
standing inside during the 20 seconds of rain. Remove connections
immediately before the shower in the two controls. The table counts
time with both shoulders covered by a nearly level roof, the assembly
supported, both feet on the floor and no wood pressing down on the
suit. A roof that comes back into place can count again.

| Rain | All pins removed | Wall secured, roof loose | All three pins |
| --- | ---: | ---: | ---: |
| Light | 17.78 s | 20.00 s | 20.00 s |
| Medium | 4.31 s | 4.41 s | 6.56 s |
| Heavy | 3.29 s | 3.46 s | 4.50 s |

In light rain the fully secured shelter provided continuous cover in
24 of 24 showers, compared with 11 of 24 with all pins removed.
Securing just the wall also worked in all 24. The roof pin helped
most in stronger rain. No arrangement retained cover throughout any
of those stronger showers. Holding the structure together kept more
water at the pilot's feet. In the paired light showers, wet boots
averaged 10.87 seconds with all three pins and 9.12 with none.

### When to leave

The pilot has about 10 cm of headroom. It heads out if the roof turns
fast enough to close that gap while the pilot walks half the span, or
if a joint breaks. It follows the original ground instead of chasing
moving wood. It leaves enough room for the whole structure to topple.
A visible piece descending overhead can prompt another move.

At each intensity we replayed seeds 1 through 96 twice with all three
pins. The pilot either stayed still or continued to watch the roof.
It stayed inside through all 96 light showers. In the 192 stronger
showers it started moving before the first break 153 times. In the
remaining 39 the break itself triggered the escape. The pilot got
out every time. Three times it moved again to dodge falling timber.
Overhead contact dropped from 38 showers to zero. The tradeoff was
more exposure to falling drops. The retreat floor extends past the
digit's water basin, so drying off there says little about the
safety of another ledge. These are tests of the opening and the
pilot's response to damage. The running visitor currently builds
the [smaller pinned tread](spaceling-freight.md#pinning-the-higher-tread).
It still needs a source of long roof stock and room to bring it home.

## Raised floor

In [Raised floor](../spaceling-lab.md#raised-floor), the pilot makes
one more trip between the wall and roof. The new piece is a 50 cm
square board, 7.5 cm thick and 11.25 kg. A 56.25 cm base leaves
8.75 cm of nominal headroom above the suit. The pilot never lifts
that 84.375 kg base.

The [builder](../../crates/engine-rapier/src/spaceling/shelter/build/floor.rs)
crosses the board, slides it about 56 cm with its boots and stops
short of the post. A pin through the broad face takes a full second
with an empty hand, a clear reach and both ends supported. Then the
pilot brings the branch back and draws the eave past the exposed
edge of the floor. A shorter overhang let wind blow drops onto the
board and under the roof in the Lab.

The pilot steps onto the board to fit the roof, walks out, then
steps back up. It stays dry through the next two Lab showers. Replaying
the walk, jump, grip and fastening controls without the planner gives
the same poses. Breaking the floor pin during the roof lift costs
the pilot its grip. Losing the floor after moving in prompts an exit.

The two builds share their approach to the wall. If the seam is
already within reach, the pilot can pin it from the landing side.
On short roof flights the branch can still be hanging almost
vertically over the wall. The pilot lowers it slowly until the tip
swings past the post. During a routine doorway check it also slows
down to step off the board. Emergency exits keep full walking speed.

On clear level ground we sampled 9,600 layouts per build, including
2,400 per build held out during development. Both builds finished
every trial with all pins intact and no knockdown, including a
7.5-second wait after re-entry. We varied gravity direction, friction,
position, side and pickup distances, and included moving supports up
to 3 m/s. The raised version starts with the board 0.95 to 1.22 m
from the post and the branch 2.70 to 3.20 m away on the same side.
All trials start with full charge and a clear landing strip.

### What keeps the boots dry?

Replay seeds 1 through 96 in the same 12:38 Clock basin as the
three-pin trials. Count each tick with water 5 cm above the sole
during 20 seconds of light rain. In both designs the pilot stayed
inside, the pins held and no falling drop touched the suit.

| Paired light showers | Mean wet time without board | With board | Drier with board |
| --- | ---: | ---: | ---: |
| Three-pin shelter versus raised shelter | 10.72 s | 6.96 s | 95 of 96 |
| Same raised shelter, remove only the board | 10.63 s | 6.96 s | 96 of 96 |

The first comparison includes the change in wall height and eave
position. Seed 40 cost nine wet ticks. In the second comparison,
finish both builds with the board in place. Remove the board and
its pin in one, let both settle for a second and give neither
pilot further controls. The board bought 3.67 dry seconds on
average. Even the smallest gain exceeded one second.

The roughly 5 cm gap behind the board exposes the ground. Clock's
two water columns here cannot resolve a drain that narrow. The mean
peak water level at the pilot was actually 1 cm higher with the board
in the second comparison. The boots sit about 5.5 cm higher under
load. That extra height buys the pilot time before a wave reaches it.

### Watch the open end

A wall can pause at the top of a swing. The pilot remembers the
height of the open end of the roof above the foot of the post.
If that height changes by at least the available headroom, it
leaves even when the roof is turning slowly. The original warning
about a fast turn and the response to a broken joint still apply.
In [medium rain at seed 11](../../scenarios/clock/src/rain/wood/canopy/construction.rs),
the pilot started moving 117 ticks before the first joint broke.
Staying put meant twelve ticks of falling timber against the suit.

| Raised shelter, 96 showers each | Overhead contact if still | With the pilot responding | Reached open ground before a break |
| --- | ---: | ---: | ---: |
| Medium | 23 | 0 | 57 |
| Heavy | 18 | 0 | 40 |

In all 192 stronger showers the pilot began moving before a joint
broke and got out without a knockdown. All 192 shelters failed and
all 192 pilots were hit by rain outside. The test provides a level
retreat beyond the water basin. A short ledge may offer no such exit.

On a fresh set of seeds, 97 through 192, the pilot again stayed
inside through 96 light showers and escaped all 192 stronger showers
without overhead contact. With the three-pin shelter on the original
96 seeds, the same warning gave 174 early starts, up from 153.
All 192 escapes still succeeded and the pilot kept all 96 light
showers under cover.

### A short ledge

How much of that success came from having a yard to run into?
In the [short ledge tests](../../scenarios/clock/src/rain/wood/canopy/construction/ledge.rs),
the pilot finishes the build on the same open site. Before rain,
trim the ground to the 3.2 m width of the digit cell collecting the
water and let the structure settle for a second. The wood, joints
and pilot keep their positions. This tests occupancy and escape.
Construction still needs room for the deliveries.

Moving the post 40 cm toward the back puts it a quarter of the cell
width from the far edge and leaves room outside the door. Compare
light rain at the two sites in the same 20-second showers.

| Seeds | Wet boots at the original site | Post 40 cm farther back | Drier at the second site |
| --- | ---: | ---: | ---: |
| 1 through 96 | 6.96 s | 2.66 s | 96 of 96 |
| 97 through 192 | 6.87 s | 2.84 s | 96 of 96 |

The move takes the pilot across the boundary between the two water
columns. Average depth at the front went from 8.9 to 9.4 cm and
at the back from 5.6 to 5.3 cm. Summing the liquid in both columns
every tick, the ledge held 2.2% more water on average at the second
site. The benefit came from standing in the shallower column.

All the shelters held in light rain. The pilot left early once,
at seed 163. Putting the open eave at the spill edge kept the boots
even drier in the first 96 showers but left no landing. These are
prepared sites. The running visitor still has to find one.

At the second site the usual stop would put the centre of the suit
35 cm beyond the lip. The [builder](../../crates/engine-rapier/src/spaceling/shelter/build/refuge.rs)
now checks the actual support. It aims to get beyond the whole
fallen structure if possible. On a shorter run, it still requires
a full roof length between the post and the near boot. It aims
30 cm inside the edge here, allowing an extra boot radius to brake.

| Storms at the second site | Overhead contact with the old stop | With the shorter run | Outside before a joint broke |
| --- | ---: | ---: | ---: |
| 192 medium | 28 | 1 | 142 |
| 192 heavy | 33 | 0 | 117 |

The old stop left every pilot under the roof. With the shorter run
all 384 pilots started moving before a break, cleared the roof and
stayed on the ledge without a knockdown. The closest approach to
the lip was 11 cm. All 384 shelters failed. In five visits drifting
wood prompted another retreat and there was no room for it. In
medium rain at seed 34 the roof came back and hit the suit for
five ticks. Getting out also costs cover. A falling drop reached the
pilot in 375 of the 384 storms. These tests apply buoyancy to timber
and measure where the suit gets wet. They leave swimming and breath
to the running visit.

In a separate dry check we broke the roof joint on both builds,
leaving either 2.1 or 2.4 m from post to edge. We varied the side,
gravity direction, friction, pickup distances and support speed up to
3 m/s. In all 960 trials the pilot stopped on the same support,
with at least 7 cm of room left during braking.

### What can a visitor find?

The Lab and the Clock rain test both start with loose stock on a
clear site. In a separate check, follow the first minute after
Falling in the [12:58 visit](spaceling-base.md#the-1258-visit) with seed
102139 and the first shower delayed by 252 ticks. Eleven separate
logs became available. All were one metre long. The visitor took
a quarter from one of them for its step.

At 12:28 on the running 4:3 Clock, seed 3268 with either a 110- or
540-tick delay gave one loose metre log. The pilot took a 75 kg
half-block for the [workshop](spaceling-freight.md) and sawed it
into a 30 kg plank and a 45 kg sled deck. A 220-tick delay yielded
no loose logs that minute. None of these openings supplied a
1.6 m roof. The [three-cut order](#a-roof-from-three-cuts) makes a
shorter roof from a half log. A complete running build still needs
a site, wood for the post and floor and a route for each trip.

### A floorboard from the workshop

The original trial kept the duel, fallen tree, operator and tested motor at 12:28:06.
Let the visitor reach the saw. At that point a
[test controller](../../scenarios/clock/src/stranded/tests/wood/step/workshop/freight/floor.rs)
takes over the suit in the running arena and orders one floorboard.
Today the test approaches the cut from both ends, once after the
12:28:10 duel and once from the east bank landing.
The usual freight job still orders a tread. These are alternative uses
of the same half log.

| Cut from a 75 kg block | Thickness | Loose piece | Still clamped to the motor |
| --- | ---: | ---: | ---: |
| Tread | 20 cm | 30 kg | 45 kg |
| Floorboard | 7.5 cm | 11.25 kg | 63.75 kg |

The hand has to reach the higher cut for a fresh second. The saw
preserves the depth of the wood whichever way the log landed. Both
pieces stay in the grove. The pilot grips the board, backs away and
lets go when its centre passes half a metre from the motor's centre.
Pulling for too long can leave the board standing on end. Once it
lands flat the pilot walks back, pins it with an empty hand for a
second and steps up.

On seed 3268, ten pre-integration openings with a working saw gave
six pulls to the right and four to the left. The board moved 1.26
to 1.28 m. The pilot stood still on it for at least five seconds in
every trial, about 6.2 cm higher than at the saw, with no new
knockdowns. The current regression keeps two openings — once after
the 12:28:10 duel and once from the east bank landing. This checks
the supply of one piece beside the motor. Getting the right pieces
to the same build site remains a separate job.

## A roof from three cuts

In [Spliced roof](../spaceling-lab.md#spliced-roof), the sixth Lab
trial, the pilot starts at a cold motor on a 75 kg half log. Each
pass of the saw leaves the clamp on the lower piece and frees a
50 cm board from the top. The pilot pulls the first one far enough
to leave room for the next two. It jumps back to the nozzle after
each of the first two pulls.

| After each cut | Loose boards | Wood under the clamp |
| --- | ---: | ---: |
| First | 11.25 kg | 63.75 kg |
| Second | 22.50 kg | 52.50 kg |
| Third | 33.75 kg | 41.25 kg |

The Lab supplies two wall blocks and a separate floorboard. After
pinning these, the pilot pushes the three cuts end to end with its
boots. It stands on the middle board, reaches one end, turns and
reaches the other. Each [splice](../../crates/engine-rapier/src/spaceling/joinery/splice.rs)
needs a full second in reach. Both boards have to bear on the same
ground with at most a centimetre of gap. The boots press the middle
board a little into the surface, so measure the actual overlap.
At least three quarters of the thicker face must meet. The joint
uses that overlap and the narrower of the two depths.

The pilot takes one end of the resulting 1.50 m beam. The hand
still grips one body. The lift check counts all three masses. Each
board keeps its own collider and can break away under load. Losing
an end in flight makes the pilot let go. Losing one after moving
in sends it back through the door, even if the centre pin holds.

The pilot pins the middle board to the post from inside. The ends
of that board have to stay within 1 cm of their starting positions
in the post's frame for the whole press. The last stroke also needs
a quiet instant in contact. At 48.85 seconds the pilot has tested
the doorway in both directions. It adds a [seventh pin](#the-seventh-pin)
from inside. In each of the next two Lab
showers we counted 94 drops in the open gauge, none inside and no
suit contact. The Lab drains away the runoff.

### Carrying a beam by one end

The first fast climb swung the beam into the boots. Waiting
0.60 seconds before accelerating sideways and aiming for at most
2.25 m/s of climb after the jump reduced the strain on the joint
at the hand. A separate blow came from the far seam hitting the
corner of a moving wall. When the wall moves toward the pilot,
the pilot now eases the beam down as it pulls back. In the other
direction too slow a descent can leave the centre short of the wall.

In two separate sets of 1,600 builds, we started with loose boards,
varied the gaps from 2.5 to 17 cm and changed the pickup distances,
friction, side, gravity direction, origin and solver iterations.
Half the floors stayed still. The others moved at up to 3 m/s.
We counted an arrival only after the pilot walked out and back in
with every joint holding and no knockdown.

| Builds | Stationary | Moving | Peak load on either splice |
| --- | ---: | ---: | ---: |
| First set | 800 of 800 | 795 of 800 | 92.5% |
| Fresh layouts | 800 of 800 | 795 of 800 | 94.5% |

All ten misses came before the roof job. Five suits tipped too far
while lifting the wall block. In five more builds the block rolled
off before the pilot could align it. The two joints survived every
completed trip. A [separate impact test](../../crates/engine-rapier/src/spaceling/tests/stack/splice.rs)
breaks one seam while the other still holds.

### Keeping the wall block clear of the boots

When the suit tips about 40° toward the hanging block, the pilot
has only 5° of balance left. Asking for 1 m/s less speed toward the
post gave five more finished builds across the two sets above. Every
stationary build kept its original timing.

In 1,800 additional layouts the ground moved at 2 to 3 m/s toward
the open side. Here braking saved 25 builds and lost six, taking the
total from 1,749 to 1,768. The block can still swing out of reach.
In a separate check that kept the stock positions fixed, the original
shelter lost one completion in 470 tries, the raised floor gained
three in 470 and the spliced roof gained eight in 503. The extra 33
tries on the spliced roof included the [regression at 3 m/s](../../crates/engine-rapier/src/spaceling/tests/stack.rs).

### What did the first six pins keep out?

The [Clock rain fixture](../../scenarios/clock/src/rain/wood/canopy/construction.rs)
starts the builder with presawn pieces, leaving 12 cm between
boards. In these trials the pilot leaves the post on its original
pin. The beam occupies three separate rain surfaces. After
construction the fixture withdraws the extra floor on both sides,
leaving a 3.2 m ledge. We let the pilot settle for one second,
then ran 20 seconds of rain for each seed from 1 to 192.

| Light showers, mean wet boot time | Solid 1.60 m roof | Spliced 1.50 m roof |
| --- | ---: | ---: |
| Original site | 6.91 s | 5.20 s |
| Post 40 cm farther back | 2.75 s | 2.17 s |

At the back, all 192 spliced shelters stayed up and no falling
drop touched the suit. Runoff still reached the boots in every
shower. The spliced build gave less wet time than the solid build
in 147 pairs. Moving the spliced build back helped in 187 pairs.
The roofs differ in mass, thickness, length and where they come to
rest. These comparisons measure the whole builds.

| Spliced roof at the back | Overhead contact if still | With the pilot responding | Outside before a break |
| --- | ---: | ---: | ---: |
| 192 medium showers | 28 | 0 | 187 |
| 192 heavy showers | 23 | 1 | 172 |

All 384 storms broke the foot of the post first. Every pilot
started moving before the break, stayed on the ledge and avoided
a knockdown. At heavy seed 174 the suit made overhead contact for
one tick on the way out. In two heavy showers drifting wood left
no room for a second retreat. At heavy seed 31, keeping still gave
67 ticks of overhead contact. The [pilot that left](../../scenarios/clock/src/rain/wood/canopy/construction/ledge.rs)
got clear at 4.68 s, before the foot broke at 5.58 s.

### The seventh pin

The other side of the base is within reach of the pilot standing
on the floorboard. The pilot can now [pin it from inside](../../crates/engine-rapier/src/spaceling/joinery/stack.rs)
after testing the door. It needs a fresh second in reach with the
post steady against the ground. The original anchor suppresses
contacts between those bodies, so the pilot checks the gap and
relative speed at the second hole. Each pin bears on the ground
with the same 15 cm square section.

The pilot first aims for holes 30 cm apart. A slight lean can
leave the underside of the post more than 1 cm off the ground
there. The pilot can step closer and try a spot 6.25 cm nearer
the centre of the post. Both spots require the same reach,
clearance between pins and fit against the ground. The closer
pin has a shorter lever arm.

Hold the fastening control to keep working at the chosen spot.
When that spot loses contact, a fresh second starts at the other
hole if it fits. The [moving floor test](../../crates/engine-rapier/src/spaceling/tests/stack.rs)
checks that the first press earns no time toward the second.
The builder allows 0.4 s to step in and a second per hole. A
poor fit leaves the original pin and the doorway in service.

We asked the pilot to brace the wall in the same 3,200 loose
stock layouts as the [beam trials](#carrying-a-beam-by-one-end).
We checked the joints again 7.5 seconds after the pilot moved
in. The ten earlier misses still failed while building the wall.

| Ground under the shelter | Braced at the original spot | Braced with a step and a choice of holes |
| --- | ---: | ---: |
| Stationary ground | 1,128 of 1,600 | 1,600 of 1,600 |
| Moving ground | 813 of 1,590 | 1,317 of 1,590 |

The pilot kept a brace in all 1,941 layouts where it had worked
before, switching to the closer hole in two. Of the 976 additional
braces, 946 used the closer hole and 30 used the original one.
On moving ground 273 pilots still had to rely on the first pin
alone. In the separate 1,800 trials moving toward the open side,
all 1,768 completed builds already used the wider spacing and
kept it.

### Two pins in rising water

We replayed the 192 weather seeds at each intensity on the same
3.2 m ledge with the post 40 cm back and the loose wall block
1.70 m from the post. Both builds started the rain at the same
age. One pilot waited the 61 ticks the other pilot took to fit
and check the second pin. After bracing the wall, the pilot
steps about 22 cm toward the exit. Its boots stay on the
floorboard and the eave still covers its helmet.

| Rain | Shelters standing with one ground pin | With two | Mean wet boot time, one → two |
| --- | ---: | ---: | ---: |
| Light | 192 | 192 | 2.18 s → 2.26 s |
| Medium | 0 | 192 | 16.25 s → 16.34 s |
| Heavy | 0 | 192 | 17.19 s → 17.21 s |

With two pins, peak load reached 54% of the outer pin's limit and
49% of the inner pin's. The pilot still headed out in all
384 stronger showers. No timber hit it overhead. The flood still
reached the boots and often covered the suit entirely.

These tests isolate the structure. Buoyancy acts on the timber,
and the suit stays on foot. They measure what remains standing
for a pilot to come back to. They cannot establish whether a
swimming pilot gets out safely.

### Back through the door

The [flood test](../../scenarios/clock/src/rain/wood/canopy/construction/ledge/flood.rs)
lets the same pools lift the pilot too. The suit senses immersion
and water over the visor. Both pilots use the same walk, jump and
swim controls. A kick while standing can launch the suit into the
roof. The [builder](../../crates/engine-rapier/src/spaceling/shelter/build/refuge.rs)
paddles through the doorway first. It kicks only when the visor is
under, the boots are clear of the ground and no roof piece is in
the way. It aims back over the ledge, leaving room to drift.

The pilot waits for half a second of steady footing with at most
2% of the suit still in water. A film on the soles can persist long
after it is safe to walk. The builder remembers the footing and
the original eave height through the swim. It checks the joints
and the motion of the roof before heading home. A new surge can
send it back out. It stays outside a broken shelter.

In each pair we let the first event drain, then started a light
shower with the same seed on the same ledge. Only the weather
restarted. The pilot, wood, pins and builder all carried over.
Wet time counts the ticks with water 5 cm above the soles, sampled
after the step. The table compares one ground pin with two across
seeds 1 through 192 at each intensity.

| First storm | Mean wet time including drain | Pilots back on the board before the next shower | Mean wet time in the next 20 s |
| --- | ---: | ---: | ---: |
| Medium | 17.26 s → 17.80 s | 0 → 192 | 10.32 s → 2.43 s |
| Heavy | 17.50 s → 18.04 s | 0 → 192 | 10.32 s → 2.47 s |

The braced pilot spent less time wet in the second shower in all
384 pairs. The saving also outweighed the cost of getting home
in the first event in every pair. In 346 it stayed inside
throughout the second shower. In the other 38 the water got high
enough to swim again. In heavy rain at seed 31, the pilot walked
home after about 27 seconds. Its boots were wet for 2.02 seconds
in the next shower, compared with 11.83 outside.

When both showers were light, both shelters survived every seed.
The braced pilot waited closer to the doorway and averaged a
little more wet time in the first 20 seconds (2.43 s versus
2.32 s). It swam in 18 of those visits, compared with 20 for the
single pin. All were back inside before the next shower.

No pilot left the ledge, fell over or fired the pack during the
flood. The biggest draw on the 24 s air reserve was under 0.8 s.
One braced pilot made overhead contact for two ticks at medium
seed 122. Four unbraced pilots made overhead contact. These counts
compare both the bracing and where the pilot waits. They apply
to the presawn ledge fixture with a fixed reading of 12:38. The
regular Clock visitor still orders a single tread at the saw.

### Flooding a wall with closer pins

For the second [flood test](../../scenarios/clock/src/rain/wood/canopy/construction/ledge/flood.rs)
we started the loose wall block 1.59 m from the post. Those 11 cm
changed how the post settled. The pilot chose the closer hole,
leaving about 23.7 cm between the pins. The pilot with one pin
waited 86 ticks. Both shelters were 2,367 ticks old when the
first storm hit. We replayed the same 192 seeds per intensity.

| First storm | Mean wet time including drain | Pilots on the board before the next shower | Mean wet time in the next 20 s |
| --- | ---: | ---: | ---: |
| Light | 2.31 s → 2.86 s | 192 → 192 | 2.31 s → 2.83 s |
| Medium | 17.15 s → 17.89 s | 0 → 192 | 10.33 s → 2.89 s |
| Heavy | 17.55 s → 17.92 s | 0 → 192 | 10.32 s → 2.87 s |

One unbraced pilot came close to going over the edge. In heavy
rain at seed 68 a surge carried the centre of the suit 5 cm
past the lip. Its boots were 2.13 m above the ledge. The pilot
paddled inward, cleared the edge as the wall broke free and
touched down at 7.45 s. The braced suit kept at least 31 cm of
clearance in that visit. Neither pilot fired the pack or fell over.

### Does it pay to come home?

Across both starting positions the extra pin and the step toward
the exit cost about half a second of wet boots in the first flood.
In every pair that started with medium or heavy rain, getting back
onto the board for the next shower more than made up for it. In
91 of those visits the braced pilot had to swim again.

| First storm | Pairs | First storm and drain | Next light shower | Both events | Pairs drier with two pins |
| --- | ---: | ---: | ---: | ---: | ---: |
| Medium or heavy | 768 | 17.36 s → 17.91 s | 10.32 s → 2.67 s | 27.68 s → 20.58 s | 768 |
| Light | 384 | 2.32 s → 2.65 s | 2.33 s → 2.61 s | 4.65 s → 5.25 s | 53 |

Each time is the mean with one ground pin followed by the mean
with two. We sum ticks before rounding. The two starts give
different wall poses, and bracing also changes where the pilot
waits. Each comparison is against the single pin in that same yard.

We stopped counting wet time when the second shower stopped.
We followed the 48 pilots still waiting for the water to fall
or walking home through the second drain. Of those, eight with
two pins and eight with one still had an intact shelter. All 16
were back inside within 3.1 seconds and finished on the original
floorboard. The other 32 settled outside their broken shelters.

### Can the workshop supply it?

The [alternate Clock order](../../scenarios/clock/src/stranded/tests/wood/step/workshop/freight/floor.rs)
starts at the same saw as the floorboard check. The Lab and Clock
use the same [sawyer](../../crates/engine-rapier/src/spaceling/shelter/mill.rs).
Both keep the three pieces the saw actually returned. Across the
12:28:10 duel (seed 12249) and the east bank landing at 12:28:40
(seed 3268), the regression checks both directions of pull and
finds the three planks and the clamped remainder in the same tree's
inventory.

In the Spliced Roof trial you can also [peg the mill at its
bare end](spaceling-mill.md#the-same-tool-in-the-lab) and
let the builder take over. It has to pull the peg to saw.

In a separate experiment we continued that order with a test
controller in the running Clock. It pushed the planks together,
joined them and flew the beam away. Flying straight ahead put
the tip against the fallen tree in six of ten openings. Flying
back across the motor left room to set the beam down. We chose
that route for all ten replays. The pilot did not choose it.

With first-shower delays of 110, 150, 210, 240, 250, 360, 380,
410, 540 and 680 ticks, the pilot left both ends resting on the
floor and walked clear without a knockdown. In the 110-tick
opening the centre moved 3.94 m from pickup to rest. The delivery
is an experiment beyond the three-cut regression. In live play a
[freight order](spaceling-freight.md) still calls for one tread.
The [house order](spaceling-house.md) uses all three boards at the site.

## Rain in a running visit

[Clock rain](../../scenarios/clock/src/rain/wood.rs) now lets supported
dry timber intercept falling drops when there is at least one upright
suit of clearance over the nearest collecting surface. It follows
the live pose. To check support, follow upward contacts that can
carry a load and intact fastenings back to a fixed or kinematic
body. This works through a loose wall or a rooted tree. Remove
the wall and a [plank and counterweight](../../scenarios/clock/src/rain/wood/canopy.rs)
can fall together, still touching. Both lose their drop colliders.

The two floor panels keep their slots. Wood at the waterline gets first use of
the six remaining slots, and only pieces in the pool displace water.
This is a limit on which objects the drop solver can see. A physical
ceiling alone does not establish a safe route or a dry floor.

Repeating the [54 starts around the climb](spaceling-freight.md#how-much-does-timing-matter)
with dry timber intercepting drops gave the same results. Of the
[earlier 66 delivery visits](spaceling-freight.md#storage-compared-with-recovery-alone),
64 matched on support, wet boots and dry footing. At the 250-tick
opening with two heavy showers the pilot gained 175 dry ticks in
the second shower. At the 540-tick opening with three light showers
it gained one in the third.

## Run the checks

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p scenario-clock --lib rain::wood
cargo test --locked --profile ci -p scenario-clock --lib cleat::riser
cargo test --locked --profile ci -p scenario-clock --lib workshop::freight::floor
cargo test --locked --profile ci -p scenario-spaceling-lab --lib shelter::tests::construction
cargo test --locked --profile ci -p engine-rapier --lib spaceling::tests::stack
cargo test --locked --profile ci -p engine-rapier --lib spaceling::tests::stand
```

The regression tests cover the banks and flat ground, including a
moving floor. They check the cuts, individual joints, entry and exit,
the drop budget and the climb during a running visit. Paired replays
cover both a light shower at seed 42 and a downpour at seed 31. The
wider geometry and weather surveys were separate experiments.
