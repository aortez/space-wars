# A treehouse above the flood

For the integrated Clock, start at [12:21:06](spaceling-visits.md).
The earlier 12:28:06 duel described here now leaves a pilot
without a motor.

The pilot can saw two boards out of its test stand, carry them up
separately and peg them to a living tree. One turns drops aside.
The other gives the boots a floor. In light rain the pilot can
stay inside from the first drop to the end of the drain. When a
flood threatens the way out, it walks off the branch, flies to a
digit and comes home after the water recedes. The house has open
sides and one standing place. The saw stays on the bank.

Rain can interrupt either delivery. The pilot can
[come back for the same board](#finishing-an-interrupted-build),
sometimes after it has floated halfway down the bank. A second
interruption can cost it [both the wood and the mill](#when-the-next-storm-arrives-early).
When the roof lands high, the pilot can now
[store the deck above the water](spaceling-loft-storage.md) before
climbing to fix the roof. When both boards land low, it can
[peg the deck to the bank](spaceling-stock.md) while it frees
the roof or cuts a replacement.
That peg also gives the pilot [a landing to aim for](spaceling-bank.md)
on the last trip back for the deck.
On the way up the pilot can [aim a little downhill](spaceling-eaves.md)
to keep rain off the high end of the deck.

## Watch a visit

Start a 4:3 Clock at 12:28:06 in 24-hour mode with seed 41660.
Disable automatic events. Advance the reading once every 60 physics
ticks, including through minute changes.

1. Preview Tanks and let the duel finish. Wait 540 ticks.
2. Preview light rain and let the bank drain. Preview Evergreen,
   wait 600 ticks and preview Falling.
3. Count from the start of Falling. Preview light rain at tick 8,400
   and heavy rain at tick 15,000. Watch through tick 19,850.

The timings below are observations of this visit. The pilot has
no schedule for the storms or the work.

| Tick | What to watch |
| ---: | --- |
| 3,433 | The auxiliary motor passes its firing test. |
| 3,973 | The pilot starts sawing the block that held the motor. |
| 4,413 | Both boards are clear. The pilot goes to fetch the roof. |
| About 4,840 | The top peg is in. After recharging, the pilot steps off the branch and flies back to the stock. |
| About 5,440 | The pilot finishes fastening the second board to the lower branch. |
| 5,489 | The pilot steps aboard, 5.28 metres above the dry bank. |
| 8,400 | The bank sinks and the tree moves. The pilot stays on the deck. |
| 15,000 | The second storm floods the bank. Watch the pilot walk clear of the roof before taking off. |
| About 19,200 | The pilot comes down to the bank, recharges and takes off toward the moving deck. |
| About 19,600 | Both original pegs still hold. The pilot is back inside. |

For the [bank house](spaceling-house.md) at this same opening,
the pilot needed three boards, two wall blocks and a peg to secure
loose timber. It got inside at tick 7,296 and had to leave even
in light rain. The elevated plan uses 22.5 kg of the original 75 kg
block. The remaining 52.5 kg stays clamped to the saw. Neither
delivery spends any of the motor's remaining fuel.

## Choosing a pair of branches

A useful [digit delivery](spaceling-freight.md) still has first
claim on the stand. The [Clock survey](../../scenarios/clock/src/stranded/workshop/house/loft.rs)
then considers the tree, the bank house and finally leaving the
tested stand in place. It checks the choice again before pulling
the ground peg.

The [flood reading](../../scenarios/clock/src/stranded/shelter/tide.rs)
records the highest water surface in strips one digit cell wide,
relative to the dry bank. The pool bed moves as the floor opens.
The pilot needs a complete shower, starting on its first tick.
It keeps measuring through the drain. An unknown strip gives no
permission to build there. The pilot considers the tree when water
by the stock reached at least half the height of the suit. It needs
a clear yard for the saw, two boards and the pickup stance.

The host supplies candidate surfaces and the flood reading. In
[High ground](../spaceling-lab.md#high-ground) these are open rails
and a painted mark. In Clock the candidate boughs have real hinges
back to an anchored trunk. The [shared survey](../../crates/engine-rapier/src/spaceling/shelter/loft/site.rs)
uses the suit's up direction and the tangent toward the stock.

- A bearing face must fit a plank and leave room for the pilot's
  boots at the lip. Check headroom for the initial ascent and the
  crossing with a swinging load.
- Budget both loaded flights separately, including time to settle
  the load, brake and land. Allow room for the farther pickup.
- Leave at least one suit height above the local flood mark and
  1.3 to 2.5 metres between the bearing faces. The two centres must
  align within 6 cm along the tangent.
- Of the pairs that pass, take the one with the shortest combined
  distance to the stock. Recheck charge and contact at pickup.

This is a local search around a known workshop. It uses the host's
inventory and pool readings. It cannot predict a later storm or
search a whole planet for another yard.

## Working from the lip

The [builder](../../crates/engine-rapier/src/spaceling/shelter/loft.rs)
uses the same walk, held jump, grip and fastening inputs as a player.
It lifts each half-metre board by one end, lets it swing under the
hand, then steers relative to the moving branch. The pack and its
charge belong to the suit. The pilot lands beside the board, opens
the hand and spends a full second within reach to drive a peg.
The [joint](../../crates/engine-rapier/src/spaceling/joinery/stack.rs)
uses the support normal under the boots. Both ends must bear even
when the branch sags. A different board or support starts the
press over.

The rails and branches support the pilot but let rain through. The
water solver follows the board's intact connections down the trunk.
A long chain of hinges still uses just one drop collider for the
board. In the Lab the pilot allows for the breeze between roof and
deck, placing the roof a little upwind. With the same breeze and a
vertical rain estimate, the same two pegs hold but drops reach
the suit. Clock uses vertical rain.

The pilot follows the overlap of the deck and the roof as the
branches move. It checks the water under the branch and 1.5 metres
toward the exit. It leaves when either reaches the lower of two
limits, half a metre above the prior flood or 75 cm below the
centre of the supporting branch. A severed branch or a lost peg
also calls for an exit. After the drain, the pilot aims for the
spot where it stood to lift the deck. Rolling debris can block
the board's old position. It checks the hinges and pegs again
before flying up to the same floor.

## Finishing an interrupted build

Rain can catch the pilot partway across the bank with the roof
swinging under one hand. It lets go. With little charge left and
the water still safely below, it can finish landing empty-handed
and recharge on a neighbouring branch before heading for a digit.
On the empty flight down to distant stock the pilot checks whether
it can reach cover directly. If it is short of charge but the route
down is still safe, it lands and recharges on the bank first.

The [Clock job](../../scenarios/clock/src/stranded/workshop/house/loft.rs)
keeps the two branch and board identities through this trip. After
the drain it checks that both branches still lead back to the trunk.
The [shared builder](../../crates/engine-rapier/src/spaceling/shelter/loft/recovery.rs)
checks the actual board contacts. Before climbing to an unfinished
roof, the pilot needs a deck it can still use. If the roof is
already aloft, it first tries to get the deck off the bank.

| What survived | What the pilot can do |
| --- | --- |
| Loose roof aloft, deck on the bank | [Carry the deck up first](spaceling-loft-storage.md). Leave it loose on its branch while working on the roof. If the landing beside the deck is blocked, try the roof first. |
| Both boards down, roof trapped or lost | [Secure the deck](spaceling-stock.md) before working on the roof if there is room to land and get back. Pull the peg on the return trip. |
| A loose board on the bank | Land beside it, line up the hand and fly it back. On a long crossing the pilot can reach 9 m/s, braking to its usual 2.6 m/s approach before the branch. |
| A board against the motor or a log | Grip the exposed end, back up, let it fall flat and jump across for a grip on the other end. |
| A board on a fallen log | Check that the log rests on the bank, bears both ends of the board and has a clear foothold. Land on the log, recharge and lift from there. |
| A board still on a branch | Fly up empty-handed. Pull a displaced board back over the bearing. If the board topples across two branches, grip it again. |
| The roof caught on the deck branch | If both identical boards are loose and the other one rests on the bank, swap their jobs. Carry the other board up for the roof and come down to fit the first as the deck. Each board keeps its peg. |
| A missing board or no room to lift it | Look for the remaining block, a working clamp and room on the nozzle side of the motor. Saw a spare and assign it to the open spot. The grove keeps any displaced board. |

A leaning board can catch on a boot. The builder estimates how
far a one-tick jump will lift the helmet, including the cut in
upward speed when the pilot releases jump. It checks the space
above the suit in the direction of local up. With room overhead
it hops to let the board fall. Under a low branch it draws the
foot sideways instead.

Both ends must sit flat before fastening. For the deck the pilot
also checks whether it can stand under the roof, allowing another
two centimetres for the branches to flex. A board can meet the first
test and fail the second. In that case the pilot tries one more short
pull, letting go while the lower end is still swinging. Waiting for
the board to hang straight down can leave it standing on end.

The spare uses the last of the three available floorboard cuts.
The pilot has already spent 22.5 kg of the original block on two
boards. Cutting a third takes another 11.25 kg, leaving 41.25 kg
on the saw. A surviving roof stays pegged throughout a deck repair.
The pilot can abandon an impossible job without spending its last
charge on a trip to an empty branch. This covers unfinished deliveries.
An interruption in the middle of sawing can still end the job.
The pilot cannot yet find another mill after a flood or repair
a completed house that loses a bearing.

The visits below describe the earlier recovery order at `cde9d41b`.
The [storage comparison](spaceling-loft-storage.md) replays these
interruptions with both orders.

### Four interruptions to watch

Use the same opening as above. Instead of the storm at tick 8,400,
start light rain at one of the ticks below. Start another light
shower at 15,000. The tick numbers count from Falling.

| First interruption | What changes |
| ---: | --- |
| 4,600 | Watch the roof board fall, then follow it downstream. A loose branch crowds the hand on the launch side. The pilot has to change ends. |
| 4,690 | The roof lands on the next branch along. The pilot moves it by hand before fastening it. |
| 5,270 | The deck lands on a floating log. The pilot finds the saw farther down the bank, takes one more cut and returns to the pegged roof. |
| 5,318 | The deck stays on the lower branch. After a pull it leans against a boot. A short hop lets it fall flat without hitting the branch overhead. |

Repeat that last visit with the shower just 14 ticks later, at 5,332.
Both pilots jump at the same point in the recovery. In the first
visit the deck lands within 2 cm of the centre of the roof. In the
second it slips 28 cm to one side as the pilot comes down. A second,
shorter pull brings the offset below 6 cm before the pilot sets
the peg.

At 4,709 the pilot can fasten the roof where it landed. Watch the
*next* delivery. The deck lies flat but the two centres are nearly
16 cm apart. In a trial without the sway allowance the pilot stayed
inside through the entire shower, then fell as the branches sprang
back after the drain. Shifting the deck about 8 cm before fastening
it kept the pilot on its feet.

### What the second trip buys

The three light-rain comparisons below cover 292 distinct combinations
of opening and interruption. For each, the earlier pilot left the house
unfinished. The returning pilot reached cover in the first storm with
the same exposure and flight time. All 292 finished before the next
shower. They kept both original boards in 270 visits, including two
where the pieces traded jobs. The other 22 needed a spare. The median
time from the end of the drain to moving in was 20.3 seconds.

| During the second light shower and drain | Earlier pilot | Returning builder |
| --- | ---: | ---: |
| Visits with pooled water 5 cm above the boots | 86 | 0 |
| Ticks with pooled water at that height | 61,195 | 0 |
| Ticks in flight | 51,873 | 0 |
| Ticks standing on the completed deck | 0 | 1,145,516 |
| Visits with a drop touching the suit | 18 | 93 |
| Ticks in contact with a drop | 29 | 624 |

The deck kept the pilot above the pool. The digits were better at
keeping off individual drops. On the deck each splash lasted six or
seven ticks and reached at most 1.9 cm above it. A visit counts as
on deck only while both pegs hold and the floorboard supports the
suit. Contact with a drop uses the oriented suit capsule.

#### Interruptions at the nine-second opening

For the 540-tick opening, repeat the two loaded flights with rain
starting every tenth tick from 4,430 through 4,780 and from 5,130
through 5,400. Add 4,735, 4,800, 4,880, 4,890, 4,910, 4,922, 4,940,
4,970, 5,010, 5,050, 5,100, 5,435, 5,441 and 5,460. Start the second
storm at 15,000. Use the same intensity for both storms and run
through tick 21,600.

Compare each visit with the pilot that left the work unfinished at
the first rain. In the last two visits the second peg was already
in place. The other 76 measure recovery. At each intensity the
first storm's wet boots, time on a digit, flight time and contacts
with individual drops were unchanged.

In light rain all 76 pilots finished the house. The median time from
the end of the drain to getting inside was 22.6 seconds, with a range
of 12.0 to 35.1 seconds.

| First job after the drain | Visits |
| --- | ---: |
| Pick up a board directly | 28 |
| Pull it free and change ends | 20 |
| Fasten it where it landed on the branch | 16 |
| Shift it along the branch | 6 |
| Lift it off a grounded log | 2 |
| Saw a spare | 4 |

The two log pickups, at 5,280 and 5,310, saved a cut each. In all,
72 pilots finished with the two boards they started with.

All 76 pilots stayed on their deck for all 298,148 ticks of the second
shower and drain. Previously the same pilots spent 11,834 ticks flying
and the rest on digits. Neither group stood in pooled water. The digits
were good cover, with just one tick of contact with a drop. In the
tree, 42 pilots stayed completely dry. The other 34 had a splash at
the sole for six or seven ticks, at most 1.9 cm above the deck.

In the medium and heavy interruptions the drain took the loose deck
and the saw. None of the 76 pilots could finish at either intensity.
They kept using the digits. The second storm measurements matched
the earlier pilot's in medium rain.

One change outside the builder affected heavy rain. A detached
motor used to keep falling for kilometres after leaving the room.
Clock now disables it once it has no joints and its top is more
than three metres below the room, the same cutoff as loose timber.
The arena removes it with the departing pilot. Removing it earlier
shifted the placement of a later digit step by 2.7 mm, enough to
change when an unpinned tread washed off.

With the motor still falling the second heavy storm measurements
matched in all 76 pairs. With it disabled, flight time changed in
ten visits by at most 11 ticks each. One pilot spent three fewer
ticks with wet boots. Contact with individual drops rose by two
ticks in total.

#### Interruptions halfway across the bank

The timing of the tank battle matters too. Take each of the 36
successful motor tests below and interrupt each loaded flight in
turn, halfway from the start of the carry to release. In these 72
light-rain visits the pilot recovered both original boards every
time. All 72 were inside for the whole second shower. In that shower
31 of the earlier pilots had water five centimetres above their
boots at some point, for 22,810 ticks between them. None of the
returning builders did. In exchange, splashes reached a boot in
15 visits. Contact with individual drops rose from 10 ticks to 100
across all 72 visits. The first storm's measurements matched in
every pair.

#### Where the board lands

In those same 36 openings, try starting the rain closer to landing.
Record the tick when the pilot releases each board for fastening
in an uninterrupted build. Start rain either 45 or 18 ticks before
that release. Keep the second light shower at tick 15,000.

| Wait after Tanks | Rain at tick | What to watch |
| ---: | ---: | --- |
| 465 | 4,707 | The lower branch catches the roof. The pilot leaves it there, flies up with the other board and comes down to tip the first one flat for the floor. |
| 1,005 | 4,488 | The roof rides downstream on a log. The pilot takes off from that log with the roof and collects the deck from beside the saw. |
| 450 | 5,300 | Timber blocks both ends of the deck. The pilot leaves it there and cuts a replacement. |
| 630 | 6,122 | The deck stands on end, topples across two branches and needs a second pull. |
| 1,005 | 5,141 | Watch the boots as the deck leans against the pilot. A sidestep lets it fall. |

The last two visits have about 1.41 metres between the branches.
At the 540-tick opening the gap is about 1.49 metres. Those eight
centimetres decide whether the pilot can safely hop.

All 144 pilots finished. In 124 visits the two boards kept their
original jobs. In two they traded places. The other 18 pilots
cut a spare. The median time from the drain to moving in was
20.3 seconds. In the second shower all 144 stayed on their decks
through the drain. No pooled water reached their boots. A splash
brushed a sole in 44 visits, for six or seven ticks each. In the
earlier visits, 55 pilots stood in pooled water during the second
shower, for a combined 38,385 ticks. The first storm measurements
were unchanged in all 144 pairs.

### When the next storm arrives early

These visits describe `cde9d41b`. Later builders can store a
board [on a branch](spaceling-loft-storage.md) or
[on the bank](spaceling-stock.md) and [recharge with the board in
hand](spaceling-crossing.md). Each comparison includes the same
103 pairs of showers.

Rain can catch a recovery trip too. Start the first shower at
4,430 and the next at 9,180. The pilot lets go of the roof with
43% charge left. It can reach the branch empty-handed, recharge
there and escape to a digit. When the deck has washed away there
is no reason to fly back up just to peg the roof.

Start the two showers at 5,318 and 10,043 instead. The second one
catches the pilot in mid-hop. The deck lands more than 10 cm from
the middle of its branch. Trying to centre it would put the pilot
up against a neighbouring branch. On returning it checks where
the deck sits relative to the roof, finds room to stand and drives
the peg without touching the board again.

At 5,270 and 10,042 the second shower catches the replacement
deck in flight. There is no fourth cut. The pilot lands on the
branch empty-handed to recharge and takes cover on a digit.
Once the water drains it picks up that same spare from the bank
and finishes the house. The original roof stays in the tree.
The spare comes to rest about 20 metres from the tree. The old
deck is nearly twice as far away. The pilot moves in at 14,933.
Start a third light shower at 15,060. The spare supports the
pilot throughout the shower and drain. Two splashes reach a
boot, for 16 ticks in total.

For a harder test, interrupt the return trip itself. We tried 103
pairs of light showers at the nine-second opening, choosing starts
around pickups, cuts, flights and landings. The second shower
started between ticks 8,600 and 10,548. In one visit the pilot was
already home. All 102 unfinished builders reached a digit within
11.1 seconds. None had to swim or took another knockdown.

Only 23 of those 102 finished afterward. In six visits the new
shower stopped work at the saw, including clearing a fresh cut.
In 72 others the deck washed out. In the last visit it lay on
the bank more than 54 metres from the tree, beyond the range of
one loaded flight.

At the first check after the second drain, the motor was gone
from the bank in all 103 visits. The 23 pilots who finished used
the same boards they had when the second shower started. Nineteen
still had both original boards. Three had already cut a spare
deck and one a spare roof. These timings deliberately catch the
pilot at work. They say little about how often that happens on
a running clock.

The position of the loose deck gives a clue about what to try next.
In 95 of the 102 interruptions the pilot was building when the
shower started. On the first wet tick, 24 deck boards were within
a metre of the height of their branch. Of those, 23 ended up in
the house. The exception was still 21 metres away horizontally.
The other 71 boards were more than 3.7 metres below their branch
and at least 27 metres away. None made it home.

Even with the roof already pegged, 39 of 63 builders lost a low
deck board. The other 24 had the board near branch height. The
[placement test](spaceling-loft-storage.md#height-and-distance)
separates the effect of height from the distance back to the tree.

A completed repair leaves the escape route open. Try light rain
at 4,430, 4,600, 4,660, 4,690, 5,160, 5,270, 5,318, 5,320, 5,332,
5,336, 5,340 or 5,390. Change the second storm at 15,000 to heavy
rain and add light rain at 21,300. All 12 pilots walked out of
the house, used a digit in the flood and came back. They had wet
boots for 12 to 14 seconds during the flood. No drop touched the
suit during the third shower and all 12 stayed on their decks
through the drain.

### Moving the first shower one tick at a time

At the 540-tick opening, try every start from 4,414 through 5,440
inclusive. This covers both trips from the first approach to the
last press on the deck peg, including the flight back down. Keep
the second light shower at 15,000 and watch through tick 21,600.
These are 1,027 timings for one yard at one seed. The matched
comparisons above include 82 of these timings.

All 1,027 pilots finished the house. They kept both boards in 992
visits, including 24 pickups from grounded logs. The other 35 cut
a spare. Nine needed the short hop. At 4,709 and 4,726 the pilot
could fasten the roof where it landed but had to shift the deck on
the next delivery. The median time to move in was 15.4 seconds
after the drain. The slowest return took 35.1 seconds.

All 4,028,921 ticks of the second shower and drain were spent on
the deck. In 409 visits the suit stayed completely dry. In the
other 618 a splash reached the sole for six to eight ticks, at most
2 cm above the deck. None reached the 5 cm wet-boot threshold.

## Matched visits

Vary the wait after Tanks from 0 to 1,080 ticks in steps of 15.
Of 73 openings at seed 41660, 36 produced a successful firing
test. Repeat those 36 with two light, two medium or two heavy
storms at the times above, ending at tick 21,960. For each of
the 108 visits, run a control with only the bank reading cleared
after the initial shower. This leaves the saw, the freight option,
the pilot and the bank plan available. The controls reproduced
the earlier bank visits' storm measures and final states.

The bank plan built 29 homes. With the reading, all 36 pilots
built in the tree. Three picked a deck about 3.4 metres high and
33 picked one about 5.3 metres high. For the 29 who built in
both runs, mean time to first occupancy fell from 124.8 to 94.7
seconds after Falling.

Each row covers all 36 pairs at that intensity, including the seven
controls without a house. Times are means per visit over both storms
and drains, 7,846 ticks in total. Wet boots means water five
centimetres above the feet on the bank or digit. Inside counts
time actually in the house. The last column counts pilots inside
at the end of the visit.

| Two storms | Wet boots, bank | Wet boots, tree | Inside, bank | Inside, tree | Home at end, bank → tree |
| --- | ---: | ---: | ---: | ---: | ---: |
| Light | 2.12 s | 0 s | 3.44 s | 130.77 s | 29 → 36 |
| Medium | 17.45 s | 13.74 s | 2.19 s | 11.25 s | 7 → 36 |
| Heavy | 28.45 s | 23.53 s | 1.72 s | 8.99 s | 0 → 36 |

- In light rain the same deck supported the pilot throughout all
  282,456 storm and drain ticks. The suit stayed above pooled water
  throughout. Checking individual drops against the oriented suit
  capsule caught two brief contacts, at delays 630 and 1,020. In
  each a drop slid past a boot for six ticks, about 0.1 seconds.
- In medium rain 24 pilots spent less time with wet boots and 12
  spent more, by at most 37 ticks. In heavy rain every pilot
  improved. The elevated pilots' wet boot readings came at digits.
  All 36 came home after each flood at both intensities. None
  swam or took a new knockdown after the firing test.
- At the nine-second opening, repeat light rain every 6,600 ticks
  from 8,400 through 61,200. The original deck carried the pilot
  for all 35,307 ticks of nine showers and drains. During those
  ticks neither pooled water nor a single drop reached the suit.
- In a separate interruption check, start the next shower during
  the work at 78 times from tick 4,430 through 5,460. By 18 seconds
  into light rain, 76 pilots had reached a digit. Two had both
  boards in place and stayed home. In heavy rain all 78 reached
  a digit.

These are selected opportunities on one Clock. With waits every
60 ticks over the same range at seeds 3268, 41647, 52115, 52441,
83359 and 102911, 114 openings produced 12 successful motor tests.
Eight led to freight work and four kept the stand. None produced
a treehouse. The [12:58 step visits](spaceling-house.md#did-the-earlier-step-change)
also matched their prior records across 54 storms, including wet
boots, dry footing, time on the original step, swimming, position
totals, knockdowns and final perch.

## Checks

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-rapier --lib spaceling::tests::stack
cargo test --locked --profile ci -p scenario-spaceling-lab --lib shelter::tests::loft
cargo test --locked --profile ci -p scenario-clock --lib workshop::loft::
cargo test --locked --profile ci -p scenario-clock --lib workshop::house::
cargo test --locked --profile ci -p scenario-clock --lib the_extra_pin_keeps_the_empty_tread
```

The [moving bank test](../../crates/engine-rapier/src/spaceling/tests/stack/loft.rs)
tilts gravity and translates the whole yard at 0.8 m/s. The pilot
flies both loads from either side, including after the two loose
boards move another 20 metres down the bank. A separate shove
pushes the loose deck sideways during fastening. The pilot has to
take hold again to leave room under the roof. The tests cover local
gravity and translation. A rotating planet with changing gravity
along the flight path is still untested.

The [Lab tests](../../scenarios/spaceling-lab/src/shelter/tests/loft.rs)
replay just the four controls on a second suit, comparing
contacts, grip and timber motion every tick. A player can also leave
a loose roof on the rack and hand the pilot back control from the bank.
One fixture starts the roof falling onto the lower rail to check
that the two pieces keep their identities when their jobs change.
The [Clock tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft.rs)
follow the 12:21 duel through the first build and also start from a
controlled landing. The [recovery tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft/recovery.rs)
interrupt real grips and flights. The [landing tests](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft/recovery/landings.rs)
check where a dropped board lands after a diversion.
Timing sweeps used local observers.
The game has no timing or site overrides for those comparisons.
