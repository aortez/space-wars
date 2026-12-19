# Earthworks

Can a tank make its own cover? In **Valley**, the fifth section of the
[Scorched terrain trial](scorched-terrain-trial.md), the green tank fires
a stream of soil into a shallow depression. The orange tank can then shoot
through the new hill. Ordinary duels, Clock and Spacewars keep their usual
weapons. This experiment is local.

## Play the trial

```sh
SPACEWARS_SCORCHED_TRIAL=valley cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

1. Let both tanks come to rest. Hold **Space** on P1 until the counter
   reaches zero, a little over four seconds. Release and watch the pile.
2. Mint strokes mark solid cells above the original valley floor. Wait
   for the clods to settle. **Settled** counts every deposit since reset,
   including any that have since broken loose.
3. Tap **Tab** to take P2. Tap **Space** three times, about 1.5 seconds
   apart. Watch the health bar and the opening each hit leaves.
4. Try again with **T**. Increase P2's power to 33 m/s or interrupt the
   soil stream halfway through. Either can let a shell clear the hill.

**J** switches the selected gun between soil and explosive shells without
resetting the terrain. **Left / Right** adjust elevation, **Up / Down**
adjust speed and **A / D** drive. **V** cycles through the terrain trials.
The comparison below uses exact input times. Small delays in manual play
can change the pile.

## What the cannon fires

Each gun draws from a separate store of 64 clods, or 16 tonnes. A clod
represents one 0.5 m cell with a mass of 0.25 t. It has the same mass and
outer radius as a shell. It leaves the muzzle with the velocity of the
moving barrel pivot plus the selected launch velocity. It has no fuse.
The feed interval is four ticks at 60 Hz. Switching loads preserves the
gun's current reload time. A blocked barrel, an empty store or insufficient
room for a new body spends no soil.

The shared loose terrain pool gives each incoming cell the same hexagonal
contact shape, friction and settling rules as an excavated clod. Clods
can collide in flight, strike tanks and roll down slopes under the usual
18 m/s² gravity. Quiet, supported groups can pack into vacant cells when
the rebuilt surface clears other bodies. A shell can strike a loose clod
before packing or dig up the new ground afterward. Fine grains follow the
[existing contact and settling rules](scorched-terrain-trial.md#where-the-motion-comes-from).

The audit counts the solid fields, loose material including fine grains,
and both unspent stores. All 10,719 cell equivalents, or 2,679.75 t,
balanced in the comparisons. The stores are an external supply. They
do not change tank mass, and the trial does not model feeder energy or
recoil. The feed rate and capacity are experimental. A large pile can
stay loose or pack in a single tick.

## Reproduce the comparison

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example valley_trial
cargo test --locked --profile ci -p scenario-scorched-earth --lib -- response::tests::valley
```

At seed 7, let the suspension settle for 90 ticks. Then fire 64 clods
at 62° and 14 m/s. Wait until 520 ticks have elapsed since the start of
the volley. Fire three shells from P2 at 5° and 31 m/s with 90 ticks
between launches. Repeat with P1 idle for the same duration.

| After | P1 health in the open | P1 health with soil | Solid cells released from the hill |
| --- | ---: | ---: | ---: |
| First shot | 75.7 | 100.0 | 11 |
| Second shot | 51.8 | 100.0 | 12 |
| Third shot | 28.3 | 75.5 | 0 |

All 64 clods became solid ground before the first shell. The crest reached
2 m above the banks. The first two hits split 12 of the released cells
into 192 fine grains. The third shot cleared the breach and hit P1.
At 33 m/s the first shell cleared the intact hill.

The [example](../scenarios/scorched-earth/examples/valley_trial.rs) varies
the soil elevation over 59°, 62° and 65°, its launch speed over 13, 14 and
15 m/s, and the shell speed over 29, 31 and 33 m/s. The three open-valley
controls all took damage from the first hit. These counts describe the
27 settings per load at one seed. They do not estimate match odds.

| Clods fired | Mass | Unhurt after one shot | After two | After three |
| ---: | ---: | ---: | ---: | ---: |
| 16 | 4 t | 0 | 0 | 0 |
| 32 | 8 t | 0 | 0 | 0 |
| 48 | 12 t | 1 | 1 | 0 |
| 64 | 16 t | 11 | 4 | 0 |

## Five ticks changed the target

Fire the full load at 65° and 13 m/s. At tick 515 after the volley
started, nine clods have packed and 55 are loose. Fire P2 at 5° and
29 m/s. The shell hits a loose clod at tick 535. It releases no solid
cells. Repeat with P2 firing at tick 520. The same 55 loose clods pack
at tick 538, two ticks before contact. This time the shell hits ground
and releases 14 cells. Nine break into fine grains. Both defenders stay
at full health.

The [regression tests](../scenarios/scorched-earth/src/response/tests/valley.rs)
check the actual contact body. This transition depends on when a group
of grains qualifies for packing. It is a consequence of the discrete
settling model. Before using this weapon in a match, compare the impact
response just before and after packing and check whether the abrupt change
feels fair.
