# The last trip to the bank

These measurements describe the original workshop branch.
See [Clock visits](spaceling-visits.md) for a running example
with the newer tank physics and the controlled comparisons.

The [temporary peg](spaceling-stock.md) gives the pilot a place
to aim on the way down from the tree. Reaching it two seconds
earlier can mean spending the next minute inside.

The pilot finished **296 homes in 322 paired visits**, up from
225. Every extra home gave it a floor above the pooled water
through another light shower. [Water still skimmed the boots](#how-rain-reached-the-boots).
In [deeper water](#still-home) the pilot could get out, wait
on a digit and return to the same deck.

The visits below use one seed and several stages of the shared
builder. Each comparison names the two versions it tests. The
[wider check](#the-wider-check) compares the final pilot with the
one that already knew how to carry a board and use a bank peg.

## Just in time

Repeat the [running treehouse visit](spaceling-loft.md#watch-a-visit)
at 12:28:06 in a 4:3 room with seed 41660. Keep the nine-second
wait after Tanks. Count ticks from Falling at 60 per second.
Start light rain at 4,660, 9,243 and 15,196.

The second shower interrupts work at the saw. The pilot recovers
the [original roof from a log](spaceling-crossing.md#off-the-log).
This time it protects the deck again first. The first peg came
loose when the drain closed. The pilot drives a new one at 13,655
and goes to get the roof. It takes two flights to bring it home.

Compare the cautious return at `c66bcf3a` with `76c1e1c5`.
Both pilots use the same hand, suit, pack and two boards.

| Tick | What to watch |
| ---: | --- |
| 14,836 | Both pilots leave the upper branch with the roof in place. |
| 15,039 | The new pilot lands beside the peg with 56.9% charge. |
| 15,131 | The hand pulls the peg out. Twelve ticks later it grips the deck. |
| 15,159 | The earlier pilot lands beside the peg with 30.4% charge. |
| 15,178 | The new pilot jumps with a full charge. |
| 15,196 | Rain starts. The new pilot has the deck in the air. The earlier one has to leave for a digit. |
| 15,458 | The hand opens over the lower branch. |
| 15,532 | The last peg holds. |
| 15,579 | The new pilot steps inside. The earlier one gets to the digit 21 ticks later. |
| 20,020 | The earlier pilot finally moves in after the drain closes. |

Both visitors finish the house. Only the new pilot uses the deck
during this shower, for 3,540 ticks or 59 seconds. Seven ticks
have drop contact, up from one on the earlier route. Neither
pilot stands in pooled water.

The [shared builder](../../crates/engine-rapier/src/spaceling/shelter/loft/approach.rs)
checks the **joint** on the waiting board. If it holds, run off
the lip, match the board's velocity and start descending in the
last two metres. The braking calculation leaves a fifth of the
steering acceleration in reserve. With loose stock, slow down
early and line up above the pickup before dropping.

### Move the shower along the last trip

Start the third light shower on every tick from 14,836 to
15,787 inclusive. This gives 952 matched pairs. The first
possible start catches the pilot leaving the upper branch.
The last catches the earlier pilot just as it moves in.

| In the third shower | `c66bcf3a` | `76c1e1c5` |
| --- | ---: | ---: |
| Earliest start that lets the pilot get inside | 15,363 | 15,180 |
| Visits with time on the deck | 425 | 608 |
| On the deck from the first drop through drainage | 1 | 184 |
| Ticks touching drops across all 952 visits | 3,059 | 4,057 |

The difference in the first row is 3.05 seconds. In 183 visits
the pilot gained a place at home during a shower it used to
spend on a digit. Another 424 had more time at home. No visit
lost time on the deck. All pilots ended up inside with both
original boards and none had wet boots. The faster route could
still leave the pilot with an [empty pack](#the-empty-return)
when it had to turn back for a digit.

## What the peg buys

Repeat the [322 paired visits](spaceling-crossing.md#which-homes-did-the-stop-save).
The earlier pilot at `938a6996` already has a peg. The later
pilot can finish a press on a dry bank as rain starts, secure
the deck before fetching a roof on a log, and land with a board
under a finished roof. The [long crossing](spaceling-crossing.md)
and the second grip on a log also contribute.

| Two light showers | Visits | Earlier homes | Homes at `c66bcf3a` |
| --- | ---: | ---: | ---: |
| Interrupt pickups, cuts and landings | 103 | 76 | 92 |
| Vary the dry interval from 6 to 42 seconds | 111 | 81 | 102 |
| Vary the opening after Tanks | 108 | 68 | 102 |
| All | 322 | 225 | 296 |

All 225 earlier homes survived. In 67 of the 71 gains, the pilot
stopped to recharge with a board in hand after the second drain.
In four, it moved in during the **first** shower. In 69, it used
both original boards. Two needed a spare already cut before the
second shower. None lost time on the deck in either shower.

At `76c1e1c5` the faster return preserved all 296 homes.
Compared with `c66bcf3a`, another 16 pilots spent part of the
second shower on the deck. Another 26 got there earlier, including
11 who were now inside from the first drop. Together those 42
visits gained 61,160 ticks on the deck. Compared with `938a6996`,
61 visits gained time on the deck during at least one shower.

At `efd35689` and `c693e8d5` all 296 homes still stood, 265
with the original pair. Of the 61 pilots who gained time inside
compared with `938a6996`, 57 had already finished the house in
the earlier visit. The median gain across those 61 was 3,545
ticks, or 59.08 seconds.

Across both showers, both the earlier and final pilots recorded
717 ticks touching drops. Contact rose in 47 visits and fell
in 49. Most of those contacts came outside the house. The
earlier pilot recorded 35 ticks inside and the final one 34.
Pooled water reached the boots in just one visit. Start the
showers at 4,430 and 8,600 to see it. Both pilots spent 935
ticks in runoff around a digit in the second shower.

### A third light shower

Test the 71 gains again at `c693e8d5`, with 50 dry seconds
after the second drain. Match each with the same opening and
three rain times at `938a6996`. Every new resident stood inside
on the deck for all 3,923 ticks of the third shower and drain.
None of the earlier pilots did.

Count wet boots when floor water reaches 5 cm above the feet or
runoff reaches the boots by a digit. That includes the approach
to a digit. Count a tick of drop contact when one or more water
parcels touch the suit capsule. A tick can meet both tests.

| Contact with water in the third shower | Earlier | New |
| --- | ---: | ---: |
| Pilots with pooled water at boot height | 55 | 0 |
| Ticks in pooled water across all visits | 39,498 | 0 |
| Pilots touched by drops | 5 | 34 |
| Ticks with drop contact across all visits | 11 | 252 |

In those 55 visits the earlier pilot encountered runoff near a
digit for 6.75 to 12.33 seconds. The treehouse kept the boots
above the pooled water. Water still moved across the deck.

### How rain reached the boots

All 42 drops that touched the pilot in the 34 wet visits
passed the **left edge** of the roof. Each fell straight down,
hit exposed wood two ticks later and slid along the floor
toward the boots. The roof and deck are both 50 cm long.
The two branches can leave the lower board sticking out.

| Across the 42 paths | Smallest | Largest |
| --- | ---: | ---: |
| Horizontal distance past the roof edge | 1.3 mm | 78.2 mm |
| Horizontal distance in from the left end of the deck | 0.6 mm | 128.9 mm |
| Downward slope of the deck to the right | 1.08° | 1.23° |
| Ticks from landing to first contact with the pilot | 7 | 13 |
| Consecutive ticks touching the suit | 5 | 7 |

For the closest pass, start the three light showers at 4,600,
9,423 and 16,346. At 17,435 the centre of a falling drop misses
the roof by 1.3 mm. At 17,437 it strikes the deck 56.3 mm from
the left end. The water reaches the pilot at 17,446 and stays
in contact through 17,452. The whole trip from the roof to the
pilot takes less than a fifth of a second.

To check, follow each parcel back by its volume, duration and
continuous path. Use the [plank positions](../../scenarios/clock/src/rain/wood.rs)
that went into each [water step](../../crates/engine-water/src/solids.rs).
The boards move before the next tick. After impact the parcel
stays on the upper face of the deck and its velocity runs along
that face. All 252 contacts are 1.2 to 2.1 cm above the soles,
below the 5 cm test for pooled water.

The [next landing](spaceling-eaves.md) puts that high end
farther under the roof by aiming a little downhill. Follow
the same drops in both visits to see where they land.

### Where construction stopped

Of the 26 unfinished houses in the original 322 visits,
18 had lost the roof after the second flood.
On five the deck was gone, and on one both were gone. Twice the
pilot still had both boards but could not finish.

Those two roofs ended up **under** their intended branch. Both
visits had an 18-second interval after the first drain. The
deck stayed pegged until the bank returned.

| Wait after Tanks | Showers start | Where the roof ended up |
| ---: | ---: | --- |
| 600 ticks | 5,366 and 10,369 | Wedged between two branches 3.36 m above the bank, with contacts above and below. |
| 780 ticks | 5,453 and 10,456 | Flat on the bank about 75 cm to the side of the target branch. |

The [survey](../../crates/engine-rapier/src/spaceling/shelter/loft/recovery.rs)
requires at least 1.5 m of horizontal clearance for the approach
from the bank. Getting this close leaves no room for the
planned launch. A sideways pull from under a branch is still an
open problem.

### Take out just the peg

To isolate the peg, find the visits where it holds on the last
dry tick before the second shower. Replay the same opening and
remove just that joint immediately before starting the rain.
Leave the deck where it is and let the pilot and the water move it.

| At `c66bcf3a`, 218 visits | Peg left in | Peg removed |
| --- | ---: | ---: |
| Same deck present 90 ticks after drainage | 218 | 4 |
| Pilot home at the end | 204 | 4 |

All four exceptions came from an eight-second dry interval.
In each, even the loose deck stayed close enough. The 14 failures
with a peg illustrate its limit. A safe floor alone cannot keep
a roof in reach.

With the faster return the pilot has already pulled the peg in
35 more visits by the time the second shower starts. That leaves
183 visits where the same experiment is possible. At
`76c1e1c5` the deck survived in all 183 visits and the pilot
completed 169 homes. Taking the joint out left just four decks
and four homes. All 35 pilots who had already pulled the peg
finished their homes.

### Put the peg back

There is a second way to catch the pilot at work. Look at the
visits where the peg is absent on the last dry tick but holds
shortly after the rain starts. Sometimes the pilot has already
pulled it out to take the deck up to the tree. A change of plan
puts the deck back on the bank.

Repeat these visits and remove just the joint five ticks after
the press. Up to that tick each pair has the same recorded
motion, charge, grip and stock.

| Press during rain | Visits | Tick of press after onset | Homes with peg | Homes without |
| --- | ---: | ---: | ---: | ---: |
| First peg | 19 | 3–76 | 13 | 0 |
| Replacement peg | 24 | 60–102 | 24 | 0 |

All 43 decks stayed through the flood with the peg. All 43 went
down the drain without it. The pilot survived every replay. A
second press can save all the work of the first trip.

### A separate check on the log pickup

Keep the nine-second opening and start rain at 4,665. Vary the
dry interval after the first drain from 6 to 42 seconds, in
one-second steps. At `938a6996` the pilot finished 26 of the 37
homes. At `76c1e1c5` it finished all 37 with the original boards.
For the 22 shortest intervals, six through 27 seconds, the peg
was still in or went in just after the first drop. Taking it out
cost the deck and the house in all 22.

Try a time between the nine and ten second starts.
Start the second shower at tick 9,174. For the
[pickup](../../crates/engine-rapier/src/spaceling/shelter/loft/recovery.rs)
the board can balance over a single support if the centre still
bears. The pilot lands a little farther back and steps in to lift
it. Driving a peg still requires support at both ends.

### Unstack the boards

Keep the same opening at 4,665 but start the second light shower
at 9,536 or 9,547. This time the water sets the roof **on top of
the deck**. The deck is too short to stand on beside the roof.
At `76c1e1c5` the pilot treated the roof as lost and looked for
replacement stock at a saw that had already washed away.

At `fc37c710` the pilot can stand on the bank beside both boards.
The bottom board must rest on the bank at both ends. The top one
must balance on that board alone. Check both contacts again at
the grip. The normal hand still has to reach the upper board first.

At 9,536 the roof ends up 7 cm off centre. The pilot takes it at
13,977 and fastens it at 14,392. The lower board moves less than
2 cm in the meantime. The pilot returns for it at 14,959 and
moves in at 15,425. At 9,547 it moves in at 15,438. Both visits
finish with the two original boards.

Move the second light shower through every tick from 9,011 to
9,759, inclusive. This covers the whole trip from the bank peg
to the log and back towards the tree, at one opening. These 749
starts overlap some of the 37 one-second intervals above.

| After the second flood | Homes | Built with both original boards |
| --- | ---: | ---: |
| `938a6996` | 184 | 0 |
| `76c1e1c5` | 747 | 747 |
| `fc37c710` | 749 | 749 |

Unstacking changed the recorded path in just the two visits
above. The other 747 matched `76c1e1c5`. In all 749 visits the
pilot found cover within 9.49 seconds, before work resumed. In
425 it took longer than at `938a6996`. No pooled water reached
the boots in either set. Drop contact increased from 194 to 716
ticks across the 749 second showers. Replaying all 749 visits
at `c693e8d5` gave the same recorded paths as `fc37c710`.

### Still home

Use the 9,536 visit again. Give the new resident 135 ticks
inside before the third shower at 15,560. Keep the same weather
up to that tick, then vary only the strength of that shower.

| Third shower | Ticks on deck during rain and drainage | First tick leaving | Ticks with wet boots | Ticks touching drops | Back inside |
| --- | ---: | ---: | ---: | ---: | ---: |
| Light | 3,923 | Stayed | 0 | 0 | Stayed |
| Medium | 342 | 15,902 | 277 | 2 | 20,049 |
| Heavy | 244 | 15,804 | 643 | 1 | 20,049 |

In heavy rain the pilot begins walking out after 4.07 seconds.
The flood covers **both** planks. Both pegs stay attached to
their original branches. The pilot waits on a digit, descends to
the bank to recharge, then flies back up. In both evacuations
the pilot steps onto the original deck 9.43 seconds after the
drain closes at 19,483. All the wet boots in these three visits
come from runoff near the digit.

### One hand

Keep the opening at 4,665 and let the pilot finish the roof.
Follow the hand back to the deck. It pulls the peg at 10,215,
grips the board at 10,227 and lets it swing. Start **heavy
rain** at any tick from 10,216 to 10,263. What matters after
the flood is which end of the deck sticks out from under a log.

| Start of second shower | Visits | What the pilot does on return | Seconds from landing to gripping the deck |
| --- | ---: | --- | ---: |
| 10,216–10,251 | 36 | Move the log first | 2.07–4.05 |
| 10,252–10,254 | 3 | Step back to reach the exposed end | 2.60 |
| 10,255–10,263 | 9 | Take the deck directly | 2.03 |

In all 48 replays at `662e086f` the pilot put the peg back
within 1.8 seconds of the first drop. It returned after the
drain closed and finished the house with both original boards.
Runoff still reached the boots near a digit for about 13
seconds during the downpour.

The two grips are just 0.35 seconds apart in the swing.

| Tick of first drop | 10,233 | 10,254 |
| --- | ---: | ---: |
| Where the deck settled relative to the old peg | 27 cm left | 26 cm right |
| Peg back in | 10,335 | 10,347 |
| Hand on the 170 kg log | 14,586–14,632 | Never |
| Hand on the 11 kg deck | 14,678 | 14,729 |
| Inside | 15,137 | 15,193 |

In the first visit the pilot moved the log more than 25 cm
while moving the deck less than 5 cm. In the second it moved
its feet back 14 cm and took the deck straight out from under
the log.

## Land before the water arrives

Keep the first shower at 4,660. Delay the second until 9,543.
The pilot now has a spare roof. The flood leaves it on a log.
The pilot pins the deck again, pulls the spare down and changes
ends to lift it. Start **heavy rain** at 14,500, during the
first flight with that board.

Clock exchanges the slab for two drain panels as the rain starts.
At `76c1e1c5` the pilot looked for a shorter landing on the
vanished slab. It rejected every spot and kept going to the old
mark. At `dedbca78` [Clock](../../scenarios/clock/src/stranded/workshop/house/loft.rs)
supplies the current floor colliders. The
[builder](../../crates/engine-rapier/src/spaceling/shelter/loft/crossing.rs)
checks their shapes immediately, before the next physics step.
It leaves braking room and looks for two metres of clear, level
footing. The chosen mark travels with a moving panel.

| Same heavy shower | Old landing | Brake for the panel |
| --- | ---: | ---: |
| Distance along the bank from the first wet tick | 11.32 m | 2.60 m |
| Touchdown and release | 14,621 | 14,547 |
| Charge at touchdown | 38% | 55% |
| Ticks spent swimming | 34 | 0 |
| First sheltered on a digit | Never | 14,928 |

The earlier pilot runs out of charge at 15,015, touches the
edge of the digit for one tick and beams out at 15,070. The
new pilot reaches cover with 2.3% left. Water later pools on
the digit for 13.85 seconds. Neither visitor finishes the house.
The short landing saved the pilot.

### Move heavy rain one tick at a time

Try every start from 14,389 through 14,621 inclusive. Compare
the same 233 flights at `76c1e1c5` and `dedbca78`. The recorded
motion, charge, grip and stock matched until the rain started
in every pair. In 129 the recorded path also matched after
that. All 104 changes were in one interval, ticks 14,453 to
14,556.

| During the third flood | Old landing | Brake for the panel |
| --- | ---: | ---: |
| Pilots who had to swim | 58 | 0 |
| Pilots who beamed out | 1 | 0 |
| Pilots who reached a sheltered digit | 232 | 233 |
| Longest wait for those who reached cover | 13.90 s | 8.15 s |
| Pilots with pooled water at boot height away from a digit | 61 | 0 |

On the new route the smallest reserve was 1.15% at a start of
14,467. Getting out of the flood earlier put the pilot on the
digit sooner. In 91 pairs it **increased** the total time
with wet boots. All 233 new pilots encountered runoff near the
digit for 13.67 to 13.85 seconds.

Every new pilot still had the deck when the drain closed, but
the spare roof was gone. All 233 jobs stopped. Saving the loose
roof or finding another source of timber remains an open problem.

## The empty return

Go back to the first two light showers at 4,660 and 9,243.
Start the third at 14,972, while the pilot is coming down for
the pegged deck. The direct climb to a digit looks affordable,
but the pilot still has to cross the edge once it reaches that
height. In the [Clock test](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft/recovery/milling.rs)
it once used the last of its charge just as it touched down.

Check the cost of both turning in flight and taking off from
rest. If either estimate exceeds the available charge, try the
same search for a clear panel as on the loaded trip. Search in
the other direction, brake from the empty suit's speed and
keep the waiting deck out of the landing zone. When the pilot
touches down, Clock takes over the trip to the digit.

At `efd35689` the pilot lands on the nearer panel at 15,022
with 61% charge. It reaches the digit at 15,389 with 2.1%
left. The stop adds 85 ticks to the trip. The house still gets
built after the drain closes.

Start the third shower on each tick from 14,836 to 15,039,
first with light rain, then heavy. The 204 light starts are
the beginning of the [952 pairs](#move-the-shower-along-the-last-trip)
above. Use `76c1e1c5` for the earlier light visits, `fc37c710`
for the earlier heavy ones and `efd35689` for both new sets.
All 408 pairs match up to the rain. Every pilot reaches a digit
and finishes with both original boards after drainage.

| During the third shower | Light, earlier | Light, new | Heavy, earlier | Heavy, new |
| --- | ---: | ---: | ---: | ---: |
| Pilots landing on the bank before climbing | 65 | 92 | 65 | 92 |
| Pilots who ran out of charge | 4 | 0 | 4 | 0 |
| Lowest charge from onset to the end of the visit | 0% | 1.59% | 0% | 1.14% |
| Longest wait for cover in seconds | 9.08 | 8.55 | 9.18 | 8.57 |
| Ticks touching drops across 204 visits | 95 | 117 | 369 | 365 |

The same 37 starts changed in each set. From 14,948 through
14,974, stopping on the bank took longer than turning directly
for the digit. At four starts, 14,970, 14,972, 14,973 and 14,974,
this kept the pilot from emptying the pack. From 14,975 through
14,984 the earlier pilot already needed to land. Braking for
the nearer panel got the pilot to cover 1.60 to 2.27 seconds
sooner. In 24 heavy visits the pilot spent longer in runoff
near the digit, by up to 1.27 seconds.

Back in the 322 paired visits, the earlier landing changed
seven paths compared with `76c1e1c5`. Every completion time and
every count of ticks inside during a shower stayed the same.
Measuring from the end of the first drain to the end of each
visit, the lowest charge across the group rose from 0.27% to
1.79%. Drop contact in the second shower rose from 321 to
341 ticks.

## Does it have to be light rain?

Change the first shower to catch the **last delivery** on
the first trip, before any boards have gone missing. Try 27
starts between 5,155 and 5,351, then a second shower at 15,000.
Give both showers the same strength. Keep the nine-second
opening. Compare `bd0eb4df` and `68b9ae7a`.

| Strength | Earlier homes | Later homes | Earlier ticks touching drops | Later ticks touching drops |
| --- | ---: | ---: | ---: | ---: |
| Light | 27 | 27 | 144 | 76 |
| Medium | 3 | 15 | 258 | 172 |
| Heavy | 3 | 15 | 204 | 236 |

Every later home used the two original boards. There were no
new knockdowns, swims or beam outs in either group. All the
pooled water the pilots encountered was near a digit. In heavy
rain the later pilot spent less time in it overall, but drops
touched the suit more often.

The result depends on **which** load the pilot is carrying.
The deck can arrive under an anchored roof. On the first trip
with the roof there is nothing yet to shelter under. In all
[745 heavy interruptions](spaceling-crossing.md#lowering-the-roof)
on the longer crossing the pilot still found cover on a digit,
but none of those visits ended in a finished house.

## One more pull

Use the nine-second opening with light showers at 5,261 and
15,000. The pilot gets the deck onto the branch under the roof
but has to leave before pegging it. On the return it grips
the board at 9,768. One end tips up against the suit. A short
hop at 9,979 leaves the end caught under a boot.

At `efd35689` the pilot gives up at 10,459. It walks off
the branch and the fall knocks it down at 10,677. The usual
approach to the grip would put the pilot over the edge.

At `c693e8d5` the [builder](../../crates/engine-rapier/src/spaceling/shelter/loft/approach.rs)
checks whether it can pull from where it stands. After the hop,
allow 1.35 seconds for the board to settle. The pilot and board
must both have support on the intended branch. The suit must
still be pressing down on the board and the normal hand must
pick that board first. Try this grip once.

The pilot takes the deck at 10,061 and lets go at 10,084. That
second pull takes 0.38 seconds. The pilot starts fastening the
deck at 10,121, finishes at 10,201 and steps inside at 10,243.
It stays there through all 3,923 ticks of the next shower and
drain. The [footwork tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft/recovery/footwork.rs)
check the grips, hop and return of the rain.

## The wider check

Keep the same seed and vary the wait after Tanks, the starts of
the showers and their strength. Compare `938a6996` with
`c693e8d5`. Of 2,975 paired visits, one deliberately forces
the bank peg out and 45 repeat another schedule. Set those
aside. The remaining 2,929 distinct schedules include the
[322 visits above](#what-the-peg-buys). Many are a single tick
apart. These numbers describe that stretch of play on this tree.

| Across 2,929 schedules | Earlier | Later |
| --- | ---: | ---: |
| Home on the deck with both pegs holding at the end | 2,535 | 2,625 |
| Home with both original boards | 2,219 | 2,359 |
| Visits with water at boot height | 865 | 865 |
| Ticks with water at boot height | 748,009 | 749,155 |
| Ticks touching drops | 13,362 | 12,123 |

All 2,535 earlier homes survived. On 715 schedules the pilot
spent longer inside during rain and drainage. On 213 it spent
less time there. Two things account for the losses.

- In five first showers the pilot moved in 2 to 13 ticks later.
  Start light rain at 5,313, 5,314, 5,315, 5,338 or 5,339. There
  was no difference in wet boots, drop contact or time inside
  in the next light shower at 15,000.
- In 208 heavy second showers the pilot left at the first
  [flood warning](../../scenarios/clock/src/stranded/workshop/house/loft.rs),
  248 ticks into the rain. The earlier pilot was still charging
  at that warning and left at 432 ticks when water threatened
  the exit. The new pilot spent 1 to 77 fewer ticks on the deck
  and 142 to 166 more ticks in pooled water near the digit.
  In 19 of these visits it turned to leave before stepping
  inside at all. It used to get 55 to 69 ticks there.

For example, try light rain at 4,430 and heavy rain at 10,160.
The pilot steps inside 178 ticks sooner, but leaves 184 ticks
sooner. It gets 125 ticks inside instead of 131. It still
comes back after the flood.

The [second pull](#one-more-pull) changed just one recorded
path across all 2,975 pairs compared with `efd35689`. That
visit had been the only lost home and the only new knockdown.
No pilot in the final set swam, beamed out or took another
knockdown after the first shower began.

## Checks

The first delivery and the two interrupted trips use the same
suit as [Spaceling Lab](spaceling-scavenging.md). Keep the
[step visits at 12:58](spaceling-base.md#matched-visits) as
a separate check. The six storm records for each of the nine
schedules still matched at `c693e8d5`.

At 4,689 a light shower leaves the roof straddling two branches.
One tick later the pilot can finish lowering it onto one and
come back to fasten it without another pull. The
[Clock tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft/recovery/crossing.rs)
now interrupt the pilot during a loaded crossing and check where
it stops and recharges. The [shared test](../../crates/engine-rapier/src/spaceling/tests/stack/loft.rs)
replaces a slab in tilted gravity and offers the farther landing
first. The pilot must choose the nearer one, keep the grip and
recover charge on both fixed and moving floors.

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-rapier --lib stack::loft
cargo test --locked --profile ci -p scenario-spaceling-lab --lib shelter::tests::loft
cargo test --locked --profile ci -p scenario-clock --lib workshop::loft
```
