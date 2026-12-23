# A plank for the rain

The original 12:28:06 example below used earlier tank physics.
For a working opening after the tank changes, see the
[Clock visits](spaceling-visits.md).

The pilot wants a step on a sheltered digit. It surveys the climb
before fetching the motor and checks it again after the proof burn.
A clear path means it can pick up the plank right where it cuts it.
A low obstruction can justify spending the rest of the charge to
slide the plank to a better launch point. Without a useful trip the
pilot looks for a place to build [in a tree](spaceling-loft.md) or
[beside the stand](spaceling-house.md). Without a job the stand
stays pegged to the bank.

The shared saw can also cut a
[floorboard for a shelter](spaceling-canopy.md#a-floorboard-from-the-workshop)
or [three boards for a roof](spaceling-canopy.md#a-roof-from-three-cuts).
These orders leave the motor on the remaining wood. The live freight
planner and the sled's clearance checks still require the 20 cm tread.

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
use 12:28:10 with seed 12249 and no delay before rain for the
direct lift. The gate visit starts at 12:27:45 with seed 41362.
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
   The plank keeps the original body ID. The deck has its own slot,
   leaving the rest of the log available later. Both pieces inherit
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

## Finding the plank again

At 12:33 the 2 turns into a 3 and the plank falls. In the 110-tick
opening it comes to rest 4.39 m left of the old step. The pilot walks
far enough to see it, but the search only covers 4 m on each side.
There is no useful lift yet. The pilot leaves, explores other digits
and returns at 12:35 when the 5 offers a fresh ledge. Rain catches
it with the plank already over the mark. It sets the wood down and
jumps on. When the 5 goes, the whole process can happen again on the 8.
Across those two later showers, time with wet boots fell from 22.30 s
to 0.67 s.

The [pilot](../../scenarios/clock/src/stranded/scavenging/repair/memory.rs)
can remember one loose step from the search or a later stroll. It uses
the suit's ordinary 2 m line of sight. The piece has to settle on the
floor. Seeing it move or finding the spot flooded invalidates the mark.
The pilot remembers the position, mass and height so it can estimate
a loaded flight from there. It checks for a new covered surface in
the old recess, a feasible lift, room to land and enough charge for
the trip. After landing it has to see the same piece again and recheck
the lift. An empty spot ends the attempt. The next search after a
successful return starts toward the bank where the plank was found.

In `e9f5e2ab`, try the 150-tick opening with medium rain first.
At 12:35 the plank rolls 46 cm off target. The job still counts as
abandoned. Once the pilot has stood dry on that plank in the rain,
it considers the piece worth looking for again.

The [memory tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/memory.rs)
use the east bank landing. A medium shower dislodges the plank.
The pilot sees it again while roaming and has to update its mark.
In another test the plank rolls more than 8 m from the last
sighting before the pilot returns.

### Three showers on the running clock

Repeat [the opening](#watch-one-delivery) with the pilot from
[`39479be4`](https://github.com/aortez/space-wars/commit/39479be42bddc49bea7436936416286936f09ddd)
and with memory. At 12:28:06 wait 110, 150, 210, 240, 250, 360, 380,
410, 540 or 680 ticks after the duel. Also try 150 at 12:28:09 and
240 at 12:26:06 and 12:28:08. These are selected deliveries from
one duel seed. Start rain one second after delivery, then twice more
at three-minute intervals between starts. Vary the first of these
three showers and keep the other two light.

Each pair matched on delivery tick, plank, position, destination and
all three rain starts. First-shower support and wet times matched too.
Count reuse when the original plank supports the suit under cover.
For wet time, count runoff reaching 5 cm above the boots on any perch
through the drain. The last two columns give the mean **sum** across
showers two and three per visit.

| First rain after delivery | Visits | Reuse in second | Reuse in both later showers | Wet before | Wet with memory |
| --- | ---: | ---: | ---: | ---: | ---: |
| Light | 13 | 2 | 2 | 13.47 s | 10.13 s |
| Medium | 13 | 6 | 4 | 8.73 s | 6.51 s |
| Heavy | 13 | 4 | 4 | 9.58 s | 8.00 s |
| All amounts | 39 | 12 | 10 | 10.59 s | 8.21 s |

The earlier pilot never stood on the plank again. All 12 returns
improved the second shower. In the third, nine pilots had over ten
seconds of support and one had just 3.87 s. Four visits got drier
and six got wetter in that shower alone.

For the 110, 250 and 540 waits at 12:28:06, try nine more schedules
apiece. Keep the timing and use light then two medium, light then
two heavy, all medium or all heavy. With all light rain, vary the
interval to 165, 185 or 190 seconds, or keep three minutes and start
the first shower three or ten seconds after delivery.

Across all 66 pairs, 24 pilots reused the plank in the second shower
and 12 in both. Combined wet time improved in 23, tied in 42 and
increased in one. In that last visit, the 540-tick opening with three
medium showers, recovery saved 11.57 s in the second storm. The plank
then washed almost 13 m from the mark. The pilot missed it and chose a
wetter roof for the third storm, losing 13.92 s there. The net loss was
2.35 s. Across all 66 visits the third storm alone averaged 7.84 s
wet before and 7.85 s with memory. Most of the benefit came on the
first return.

## A higher ledge

Try the 540-tick opening at 12:28:06 with three medium showers.
When the 2 disappears at 12:33, the current carries the plank 13 m
to the left. The search below the old ledge misses it. On a later
walk the pilot spots it near the base of the other minute digit.
That 3 has stayed put. One side of its upper ledge saw just 11 cm of
water in the first storm. The plank is 20 cm thick lying flat.

The suit cannot lift 30 kg all the way there in one flight. The pilot
sets the plank down 28.55 m above the floor, climbs on and recharges.
Six seconds later it steps off, turns around, takes a fresh grip and
lifts the plank another 16 m. It stands on the wood throughout the
second shower and drain, then leaves it behind for over a minute
while exploring. When the third shower starts, it gets back in 2.12 s.
Its wet time across both later showers falls from 28.20 s to 4.95 s.

The [pilot](../../scenarios/clock/src/stranded/scavenging/step/storage.rs)
looks for storage when it comes to rest after spotting the missing
piece. The old site must have suffered repeated losses or digit
changes. For a lone step it compares sheltered landings on other,
steadier digits with a full shower of readings. It favors the driest
half that would have kept the top clear, then the lower total flight
cost. It tries a direct lift first. A stop on the same digit as the
destination works only if each loaded flight leaves a landing reserve.

The pilot checks the route again at pickup. If the jump rolls the
wood at the stop, the pilot can still rest on it with steady contact
and room for its boots. The second lift needs a full pack, a clear
landing and a workable stance beside the actual piece. An obstruction
can leave a usable step on the lower shelf. The final placement still
has to meet the usual tolerance.

An empty plank can float in water that never reached the boots. If
the last shower could have floated the stored plank even on the drier
half, the pilot explores the tops in fair weather when it has a choice.
In the 540-tick visit, a trial with the same lifts and an outing to
the floor left the pilot still climbing when the wood floated. It
spent 22.75 s wet in the third shower. Exploring above the step cut
that to 3.75 s. Nothing anchors the wood. A changing glyph, a flood
or an impact can still dislodge it.

### Storage compared with recovery alone

Repeat the [same 66 selected visits](#three-showers-on-the-running-clock)
against `e9f5e2ab`. All pairs matched on the original delivery, the
three rain starts and the first shower's support and wet times.
The pilot moved the plank to another digit in 19 visits. It made two
lifts in 18 and reached the new site directly in one. The other 47
visits had the same measured outcomes.

| Across the 66 visits | Recovery alone | With storage |
| --- | ---: | ---: |
| Original plank underfoot in storm two | 24 | 30 |
| Original plank underfoot in storm three | 12 | 23 |
| Original plank underfoot in both | 12 | 22 |
| Mean support on that plank, storms two and three | 24.25 s | 45.40 s |
| Mean wet time, storms two and three | 13.83 s | 10.90 s |
| Mean dry time under cover, storms two and three | 109.43 s | 112.99 s |

Wet time fell in 17 visits and tied in 49. No previously observed
return to the plank was lost. Flying in the rain can still cost time
under cover. In the 150-tick opening at 12:28:06 with medium rain
then two light showers, the pilot had 47 fewer ticks of dry support
even though its boots stayed dry in both later storms. These are
selected successful deliveries from one duel seed. They do not
measure how often a random visitor can build or keep a shelter.

## Securing the stored plank

Use the [same opening](#watch-one-delivery) with a 110-tick wait after
the duel. Start a light shower one second after the first plank delivery,
another light shower 167 seconds later and a medium shower 237 seconds
after that. Keep the face running. The pilot loses the plank when the 2
changes, finds it again and puts it on the bottom ledge of the other 3.
The plank lies flat. Six centimetres of water can float it without the
pilot aboard. Even the drier half of the ledge saw ten.

The [pilot](../../scenarios/clock/src/stranded/scavenging/step/brace.rs)
stays for the full 75-second watch. Its weight already holds the plank
down. Before leaving to explore, it looks for the remainder of the log
that supplied this step. The sled keeps its deck. A quarter of the
remaining half log supplies an 18.75 kg cleat. The shorter tip cannot
supply another cleat. It can still supply a
[loose step](#two-heights-on-one-ledge).

A bough hangs over the far end. The pilot checks the exposed face and
the walk back to the landing spot, cuts the block, then pulls it about
1.5 m clear. It checks the loaded flight and fuel reserve again and
takes off without releasing the grip. On the ledge it tips the block
over the edge of the plank and jumps onto it to reach both pieces.
The [same two joints](spaceling-joinery.md) peg the cleat to the digit
and join it to the plank. The trip through fastening takes 15 seconds.
The pilot is back on the original plank before the next shower.

### What the joints hold

Repeat that visit and start the pilot's departure four seconds before
the third storm. Leave the build alone in one replay. In the other,
release both joints when the rain starts. Measure the greatest movement
of the plank's centre from its position before departure, through the
drain. Vary only the third shower.

| Third shower | Fastened | Both joints released |
| --- | ---: | ---: |
| Light | 0.6 cm | 7.3 cm |
| Medium | 4.2 cm | Washed away |
| Heavy | 3.8 cm | Washed away |

In medium rain, releasing either joint alone also lost the plank.
The peg depends on that digit cell. A change of glyph can still drop
the assembly.

### What the pilot gains

With the pilot free to stay or leave, compare against `aa105a44`.
Repeat the opening above with 167, 210, 237, 240 or 260 seconds between
the last two starts, each with light, medium and heavy final rain.
All 15 pairs matched through the second drain. The first two intervals
bring rain during the watch. All six outcomes there were unchanged.
The pilot fitted the cleat in the other nine.

| Mean over all 15 final showers | Loose plank | With the option to secure it |
| --- | ---: | ---: |
| On the original plank under cover | 58.52 s | 59.78 s |
| Dry footing under any roof | 57.05 s | 58.36 s |
| Wet boots on any perch | 5.62 s | 5.56 s |

Dry footing improved in eight visits and tied in seven. In the
237-second medium case the pilot stayed on the plank for the full
65.4 seconds and gained 3.95 seconds of dry footing. More time on a
perch can also mean more time in runoff. Wet time fell in four visits
and rose in two, by 0.10 s in the 237-second heavy shower and 2.25 s
in the 240-second medium shower.

The [previous 66 visits](#storage-compared-with-recovery-alone)
matched on support, wet time and dry footing in all three showers.
None produced this build. The pilot needs a flat step at its final
site, a complete shower of depth readings, a surviving matching log
with a clear approach, and time to work. In many visits the drain
took the log before the pilot recovered the plank.

## Two heights on one ledge

Repeat the [110-tick opening](#securing-the-stored-plank) and start
the third shower 260 seconds after the second one. The pilot has
fastened the recovered plank and climbed back onto it. The sled deck
and motor are out of reach. The same log still has a short exposed end.

The [pilot](../../scenarios/clock/src/stranded/scavenging/step/riser.rs)
uses the higher of the two water marks from the last complete shower.
On this ledge they were 10 and 23 cm. The plank is 20 cm tall. The
pilot will only spend the remaining stock if water reached plank
height somewhere on the ledge and the proposed step would clear it.
The pilot needs a full charge, a clear approach and a flat cleat on
the approach side. Losing either joint before the cut cancels the job.

The hand can reach under a branch that the suit cannot walk under.
The pilot checks clearance for the wood from the exposed face and
standing room from the near side of the suit. The [last cut](../../scenarios/clock/src/evergreen/crosscut.rs)
splits the remaining 37.5 cm of timber in half. The tip keeps its
foliage. The pilot pulls the 28.125 kg board into the open and flies
it up with the same grip. Fuel falls to about 16% on landing.

Standing on the plank, the pilot opens the hand over the edge. The
board tips onto the 12.5 cm cleat. The pilot waits for a stable,
flat contact before jumping and checks both contacts again after
landing. The boots are about 10 cm higher. In the first version the
trip from departure to stable footing took 14.15 seconds. The board
could slide away. The pilot now tries to [pin it](#pinning-the-higher-tread).
The pilot keeps its landing and repair records for
the original plank and gives it no credit for dry time on the board.

In the medium shower the pilot stood on the new board for 2,562 ticks
(42.7 seconds), until the 3 changed to a 4 at 12:40. The shelf
vanished, the wood fell and the pilot flew to another roof.
Recovering the whole three-piece assembly after a fall remains open.

### Did the extra height help?

Compare the first version of the higher step (`1c6d19e3`) with
`a34fa805`, where the pilot can fasten the plank and then leave
to explore. Start the last shower after 167, 210, 237,
240, 242, 245, 248.5, 251, 253, 254, 255, 260, 265 or 270 seconds,
once each in light, medium and heavy rain. All 42 pairs matched
through the second drain. The [earlier 66 visits](#storage-compared-with-recovery-alone)
also matched on original plank support, dry footing and wet time in
all three showers.

Count the final shower through the drain, including time after
a change of roof. The upper step counts only while the pilot stands
on the board, the board rests on the cleat and both joints hold.
At 254 seconds rain interrupted the final balance check. The job
read as abandoned, but those contacts held for 48.7 seconds.

| Mean over 42 final showers | Secured plank | With the option to add a board |
| --- | ---: | ---: |
| Standing on the original plank under cover | 51.02 s | 37.21 s |
| Standing on the loose board under cover | 0 s | 14.96 s |
| Dry footing under any roof | 56.68 s | 57.82 s |
| Wet boots on any perch | 4.87 s | 4.91 s |

Dry footing improved in 24 pairs and tied in 12. The six losses
came at 242 and 245 seconds, during the trip down. Getting back
cost up to 2.30 seconds of dry footing. When rain arrived during
the ascent at 248.5 seconds the pilot dropped the board and spent
about 52 seconds back on the plank.

For the 12 starts after a completed build (255 through 270 seconds),
run a third control. Extend the pilot's watch on the original plank
by 75 seconds just before it would head out. This keeps it at home
when the shower starts. Leave the weather and the response to rain
alone.

| Mean over those 12 final showers | Free to explore | Longer watch on plank | Built and climbed |
| --- | ---: | ---: | ---: |
| Dry footing under any roof | 56.07 s | 58.42 s | 58.73 s |
| Wet boots on any perch | 4.23 s | 4.66 s | 4.41 s |

Most of the gain came from being home when it rained. Compared with
staying on the plank, the higher step saved an average of 0.75 seconds
of wet boots in the four heavy showers. It cost up to 1.75 seconds
of extra wet boots in medium rain. The board also shifts the pilot
sideways and displaces water. These are alternate builds on one
running clock. They do not isolate height or estimate the odds of
finishing a build on a random visit.

## The first splash

Start the third shower at 253 seconds in the same visit. The pilot
has released the board. Rain interrupts the job before it can climb.
The lower plank is dry at first. When runoff reaches 5 cm up the
suit, the pilot has a short window to use the board before it floats.

The [shelter decision](../../scenarios/clock/src/stranded/shelter/levels.rs)
allows one attempt per shower. The boots must be steady on the
remembered plank. The [landing check](../../scenarios/clock/src/stranded/scavenging/step/riser.rs)
looks up the loose board from the last lift and checks the peg,
the seam, the contact with the cleat and both edges. It rules out a
wet, tilted or overhanging tread, a blocked jump and a trip that would
spend the escape reserve. A tap on jump starts the climb. The pilot
steers toward the centre and uses the usual jetpack brake to land,
tracking the high corner if the water tips the board during the hop.
The interrupted job stays abandoned. The pilot still remembers the
original plank for a return or repair.

In medium rain this gave the pilot 41.67 seconds on the upper board.
Wet time on any perch fell from 8.88 to 5.97 seconds. Dry footing
under cover rose from 54.17 to 56.83 seconds. These counts include
the drain and the move to another roof at 12:40. Time in the air
counts toward neither. Of the 42 starts above, only this shower and
the heavy one at 253 seconds changed. Both improved.

### How much does timing matter?

Compare with `1c6d19e3` every quarter second from 250.5 through 254
seconds, plus ticks 15100, 15160 and 15200 after the second shower
started. Run light, medium and heavy rain at each of those 18 times.
The opening and both earlier showers matched through the second
drain. Count support on the upper board only with both joints intact
and the board bearing on the cleat.

| Mean per final shower | Before | With a climb on wet boots |
| --- | ---: | ---: |
| Dry footing under cover, all 54 | 57.99 s | 58.46 s |
| Wet boots, all 54 | 4.93 s | 4.37 s |
| Dry footing under cover, 16 new climbs | 54.79 s | 56.37 s |
| Wet boots, 16 new climbs | 8.23 s | 6.32 s |
| Supported on the higher board, 16 new climbs | 0 s | 40.33 s |

Dry footing improved 15 times and tied 38 times. Heavy rain at
252.5 seconds cost 40 dry ticks (0.67 s) and added 12 wet ticks
(0.20 s). Moving costs time off the wood. The board also changes
the flow. The pilot stays up if the lower step briefly clears.
Walking down in a separate trial cost an average of 0.50 seconds
of dry footing across 14 medium and heavy showers. The usual escape
to another roof is still available.

The timing sweep measures a small window on one clock where the
pilot already found the material and did the work. It says little
about how often a visitor can get this far.

## Pinning the higher tread

When the board comes to rest on the cleat, the pilot can reach the
seam from the lower plank. It works for one second with an empty
hand. The [same joint](../../crates/engine-rapier/src/spaceling/joinery/stack.rs)
secures the wall and roof in [Build a Shelter](spaceling-canopy.md#three-pins).
It takes the load where the pilot left the timber.

Rain interrupts the work. If the board is still loose the pilot can
use the [first splash](#the-first-splash) to judge a later climb.
A storm that catches the pilot in midair over a pinned board leaves
the pilot in control of its landing. A broken peg or missing board
still costs the pilot the higher step.

### What happens when the pilot leaves?

Use the [110-tick opening](#securing-the-stored-plank). After the
second shower starts, wait 257 seconds, by which time the pilot is
on the new tread. End the visit early, wait three more seconds and
start the next shower. For the paired control, remove only the upper
joint just before the pilot leaves. Count time supported on the
cleat until the digit changes at 12:40.

| Weather | Loose tread | Pinned tread |
| --- | ---: | ---: |
| Dry | 42.68 s | 42.68 s |
| Light | 42.68 s | 42.68 s |
| Medium | 7.88 s | 42.68 s |
| Heavy | 16.90 s | 42.68 s |

With the pilot standing on it, both versions stayed up for the
whole interval in all four replays. The pin replaces the pilot's
weight when it leaves. This is one timing on a single ledge.

### What happens if the pilot stays?

Compare with `48c3ca6a` at 25 starts from 253 to 295 seconds after
the second shower, including both sides of the last tick of work.
Replay each with light, medium and heavy rain. The delivery and the
first two showers matched in all 75 pairs. Count the last shower
through the drain, including the move when the digit changes.

| Mean per last shower | Loose tread | Attempt the pin |
| --- | ---: | ---: |
| Wet boots | 4.59 s | 4.42 s |
| Dry footing under cover | 58.44 s | 58.52 s |
| Supported on either piece | 43.71 s | 43.60 s |

The pilot finished the pin in 45 visits. Those averaged 0.32 seconds
less with wet boots. In the other 30 it lost time to the interruption
and averaged 0.05 seconds more. Across all 75, wet time fell in 20,
matched in 36 and rose in 19. The largest gain and loss both came in
medium rain. Starting at 255 seconds saved 2.75 seconds of wet boots.
Starting 100 ticks earlier cost 3.45 seconds. A stronger joint protects
the unattended stock more reliably than it keeps the pilot dry.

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
without a delivery, pickup after a digit change and the return for a
washed-away plank. The [storage tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/memory/storage.rs)
follow both grips, an off-center stop, a blocked destination and the
return to the unattended plank.
The [cleat tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/memory/cleat.rs)
follow the second cut, a walk and flight with one grip, a rain
interruption and the paired unattended medium shower.
The [riser tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/memory/cleat/riser.rs)
check timber mass, a broken peg before cutting, storms during lifting,
fitting and climbing, and a paired unattended medium shower.
The [two-level tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/memory/cleat/riser/levels.rs)
follow the jump, braking and landing after an interruption. They
also check a light shower, a low ceiling and a missing peg.
The Clock gate test uses a 60 cm opening with a 1.40 m top and checks
the sled crossing. The paired rain test checks the first 20 seconds
of the light shower. The larger comparisons were separate replay runs.
