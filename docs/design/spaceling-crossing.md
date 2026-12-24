# Two flights with one grip

These measurements describe the original workshop branch.
See [Clock visits](spaceling-visits.md) for a running example
with the newer tank physics and the controlled comparisons.

The [peg on the bank](spaceling-stock.md) saved the floorboard.
The roof washed almost 55 metres from the tree. The pilot could
reach it empty-handed, but a full pack would run out on the way
home with the load.

The pilot now looks for somewhere to land between the board and
the tree. It keeps the board in hand while the pack recharges.
After it fastens the roof, it flies back to fetch the floor.

Later, the pilot also learned to [get a board down from a
log](#off-the-log). That matters when rain interrupts a cut and
the pilot comes back to find the original board usable again.

The [last trip to the bank](spaceling-bank.md) follows the same
pair of boards into a third shower and compares two routes back
to the deck.

## Watch the stop

Set up the [running treehouse visit](spaceling-loft.md#watch-a-visit)
at 4:3 with seed 41660 and the clock at 12:28:06. Wait nine
seconds after Tanks for the setup rain. Count from Falling at 60
ticks per second. Preview light rain at 4,600, 8,989 and 15,720.

| Tick | What to look for |
| ---: | --- |
| 8,946 | The pilot drives a peg through the deck into the bank. |
| 8,989 | Rain returns. The deck travels with a drain panel. |
| 12,912 | The panel gives way to the slab. The peg comes loose. The deck stays. |
| 13,417 | The pilot pulls the roof free of a log and lets go to jump across it. |
| 13,663 | The hand closes on the far end of the same roof board. |
| 13,698 | First jump with a full pack. |
| 13,976 | The pilot has crossed 28.21 m along the bank. The boots touch down beside the deck with 27.7% charge left. |
| 14,150 | After 2.90 seconds on the bank, the pilot jumps with a full pack again. |
| 14,417 | The pilot opens the hand at the upper branch with 29.7% left. That grip lasted 12.57 seconds. |
| 14,516 | The roof peg holds. The pilot can fly back empty. |
| 15,078 | The pilot grips the deck. This delivery takes one flight. |
| 15,492 and 15,541 | The second peg holds. The pilot steps inside. |
| 15,720 | The next shower starts. The pilot stays dry on the deck for every tick of rain and drainage. |

Remove just the deck joint on the last dry tick before 8,989.
The deck disappears down the drain. The pilot spends the next
shower on a digit.

## Spending the charge

The [shared builder](../../crates/engine-rapier/src/spaceling/shelter/loft/crossing.rs)
tries a direct flight first. It uses the suit and timber masses,
the jump cost, the climb and the crossing time. If the roof still
needs fastening, the empty trip back to the deck and the loaded
deck delivery must still fit in one flight each.

For a long lift beyond that range, start halfway along the bank.
Search up to four metres either side in one-metre steps. Check the
cost of each flight, the clearance for the swinging end on approach
and two metres of level footing at the stop. A moving bank carries
the landing mark with it. A fixed mark stays in the world when
Clock swaps the slab for drain panels.

At takeoff the builder checks the route again. It needs steady
footing, the right board in the ordinary grip and a full pack.
The same checks apply after a [player hands over the load](../spaceling-lab.md#high-ground).
If the last leg no longer fits, the builder stops. It cannot
string together an arbitrary number of hops.

One visit starts the showers at 4,430 and 9,180. The pilot lands
on a log that rocks briefly underfoot. [Clock](../../scenarios/clock/src/stranded/workshop/house/loft.rs)
allows up to 0.2 seconds to inspect the roof again while the
pilot is still standing on that log in dry weather. The pilot
then lifts the board off the log and stops on the bank to recharge.

## Which homes did the stop save?

Compare `938a6996` with `a8636adc` on the same running clock.
Both builders have the temporary peg. Count a home when both
boards are fastened to the branches and the pilot ends inside.

| Two light showers | Visits | Before | With a stop available | Gained |
| --- | ---: | ---: | ---: | ---: |
| [Interrupt work around pickups, cuts and landings](spaceling-stock.md#what-changed-on-the-running-clock) | 103 | 76 | 82 | 6 |
| Leave 6 through 42 dry seconds at three first showers | 111 | 81 | 92 | 11 |
| [Vary the opening at three dry intervals](spaceling-stock.md#change-the-timing-of-the-tank-battle) | 108 | 68 | 96 | 28 |
| All | 322 | 225 | 270 | 45 |

The wait after Tanks and the two shower starts distinguish all
322 visits. They share one seed. In the last group every gain
came at the eight-second interval, taking it from 0 to 28 homes
in 36 attempts. The 18 and 26 second intervals kept 32 and 36
homes respectively.

The two builders followed the same recorded paths through the
second drain. In 277 visits they also matched afterward. In all
45 gains the deck had a peg on the last dry tick. The pilot kept
the same grip through both roof flights. In 44 it used the two
original boards. At 4,660 with 15 dry seconds it had already cut
a spare before the second shower.

The stop took 2.28 to 2.95 seconds. On landing, 26% to 43% of
the charge remained. From the end of drainage to moving in took
37.1 to 44.9 seconds, with a median of 43.9.

Of the 52 misses, 26 had lost the deck after drainage. In 12 more
the deck survived but the roof was gone. Nine still had both
boards in the world. The other five had been interrupted at the
saw with no complete pair to trace. These timings favour a
[particular workshop](spaceling-stock.md#how-often-is-there-a-workshop).
They cannot predict how often a visitor will build a home.

## A third shower

Replay each of the 45 gains with a light shower 50 seconds after
the second drain closes. This is 3.2 seconds later than the
shower in the example above. The pilot stayed on the actual deck
for all 3,923 ticks of rain and drainage in every visit. No
pooled water reached the boots. In 28 visits the suit also stayed
clear of individual drops. In the other 17, drops touched it for
149 ticks in total, 1.2 to 2.1 cm above the soles.

In the matching visits without a recharge stop, the pilots took
cover on digits. No drops touched them. In 42 of those visits the
pilot stood in pooled water for 740 ticks, about 12.3 seconds.

## Heavy rain before the roof is up

The pilot can give up a delivery for a sheltered digit. On the
first crossing [Clock](../../scenarios/clock/src/stranded/workshop/house/loft.rs)
checks whether the suit can turn and climb from its current
velocity. It also budgets the climb from rest. If either check
fails, the pilot brakes for an earlier clear landing, then opens
the hand on the ground. A pilot already approaching the upper
branch can land there to recharge instead.

For each of the 45 gains, start a heavy third shower 60% of
the way through the first flight. Repeat during the recharge and
again during the second flight. In all 135 visits the pilot got
to a digit without swimming or taking another knockdown. The
wait from rain to shelter was 5.48 to 9.63 seconds. Both boards
were gone at the end of every visit. The temporary peg that
protected the deck in the second storm was already gone.

## Off the log

Replay the opening above at `bd0eb4df`. Start the two light
showers at 4,660 and 9,243. The first flood strands the roof on
a log. The pilot can see it but cannot make a safe pickup, so it
goes back to the saw.

| Tick | What to look for |
| ---: | --- |
| 9,006 | The pilot pins the deck to the bank. |
| 9,184 and 9,185 | A new cut separates a spare from the stock. The hand closes on the spare. |
| 9,236 | The hand opens. Seven ticks later it rains again. |
| 11,540 | The spare has fallen over 11 m down the drain. The original roof is riding a log. |
| 13,166 | The drain has closed. The roof has moved almost 28 m along the bank. |
| 13,573 | The pilot lands on the log. Only the near end has room for both boots. |
| 13,587 | The hand closes on the original roof. The pilot backs off the log with the board. |
| 13,634 and 13,692 | The boots reach the bank. Once there is room to turn, the pilot sets the board down. |
| 13,854 | After jumping across, the pilot grips the opposite end. |
| 13,889 to 14,480 | Two flights with a 2.38 s stop. The pilot keeps the same grip for 10.43 s. |
| 14,579 | The roof peg holds. |
| 15,120 | The pilot picks up the original deck. |
| 15,534 and 15,580 | The second peg holds. The pilot moves in. |

The [Clock workshop](../../scenarios/clock/src/stranded/workshop/house/timber.rs)
cancels a pending cut when work stops. If this was a replacement
job, it remembers the boards it was trying to use. On return it
checks the original pair, then any spare already cut for the
missing board. Unused wood stays in the world.

The [shared builder](../../crates/engine-rapier/src/spaceling/shelter/loft/recovery.rs)
tries the usual lifting grip first. To pull from the other side
it needs a grounded log, room for the suit and a clear step down
of at most one suit height. The hand stays closed through the
step down. The pilot checks the space again with the board in
hand before letting go to change sides.

### Which trips changed?

Repeat the 322 visits with `4de97d98`. The pilot kept all 270
homes and finished 12 more. The nine new roof pickups all
started on a log. Remove just the deck peg before the second
shower and all nine decks wash away. In the other three visits
the roof was already fastened. The two flights brought the deck
home instead.

| First shower | Second shower starts that gained a home | What came back |
| ---: | --- | --- |
| 4,660 | 9,040, 9,063, 9,093, 9,123, 9,183, 9,243, 9,255, 9,303 | Original roof |
| 4,660 | 9,543 | Spare roof, already cut and assigned |
| 5,270 | 9,585, 9,651, 9,704 | Original deck |

In 11 of the 12 new homes the pilot went back to the original
boards after rain interrupted the saw job. In six of those visits
the cut was still to come. In the other five, the spare was loose
and washed away. At 5,270 and 9,651 the pilot was still holding
the spare when it started raining. The hand opened on the first
wet tick.

Across both changes, 55 of the 57 gains used both original boards.
The other two used a spare cut before the second shower. Start a
third light shower after 50 dry seconds. All 57 pilots stood on
their decks through the full shower and drain. In the matching
visits with `938a6996`, 51 stood in pooled water on digits for
12.33 seconds each. In the houses none did. Individual drops
touched 27 residents for a total of 217 ticks, up from zero.

There were still 40 misses. The deck was missing in 26. In 12
more the deck survived without the roof. Both boards were still
there in two visits, but the pilot could not finish the job.

## Where can the pilot land in a hurry?

Use the two visits above at `bd0eb4df`. Start a heavy third
shower one tick later in each replay. Record when the pilot
reaches a sheltered digit and the lowest charge on the way.
A suit can coast onto a digit with an empty pack.

### Falling toward the log

At 25 m/s down, full thrust takes 1.14 seconds and another
14 metres to stop the fall. The pilot still has to accelerate
upward. [Clock](../../scenarios/clock/src/stranded/flight.rs)
uses the actual velocity to budget the climb. A lower digit can
be a better choice. When already braking above a dry, steady
log, the pilot can land there to recharge.

If the pilot has started backing off with the roof, it opens the
hand immediately. The [builder](../../crates/engine-rapier/src/spaceling/shelter/loft/departure.rs)
allows 0.4 seconds to slide off the edge plus time to fall one
suit height before handing control back to Clock.

Start rain at 13,377 through 13,889 on the [log trip](#off-the-log).
At `4de97d98` the pilot beamed out 15 times and emptied the pack
on the way to cover 62 more times. At `bd0eb4df` all 513 pilots
reached cover with at least 1.3% charge left. At 13,560 the
earlier pilot beamed out. The new one touched down on the log
15 ticks later and reached cover 6.72 seconds after rain began.

### Lowering the roof

Start rain at 13,686 through 14,430 on the [long crossing](#watch-the-stop).
A pilot who needs to land on the upper branch anyway can finish
lowering the roof in the last two metres. The estimated burn with
the load must leave at least 10% charge. Dropping the board can
put it right under the boots.

At `a8636adc` the pilot fell at 14,384 and 14,385. At `bd0eb4df`
it stayed upright and reached cover in all 745 visits. In the
46 visits where the landing changed, the pilot took 0.23 seconds
longer to reach a digit and spent 1.92 seconds longer in pooled
water there on average. None of the 745 pilots finished the
house after that flood.

## Checks

The comparisons use local replays. The [Clock regressions](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft/recovery/crossing.rs)
cover the rocking log and a forced landing in rain. The
[engine checks](../../crates/engine-rapier/src/spaceling/tests/stack/loft.rs)
cross a moving bank in both directions under tilted gravity and
reject a blocked approach. The Lab checks a handover at 28% charge.

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-rapier --lib stack::loft
cargo test --locked --profile ci -p scenario-spaceling-lab --lib shelter::tests::loft
cargo test --locked --profile ci -p scenario-clock --lib workshop::loft
```
