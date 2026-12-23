# Watching a Clock pilot build

Start with **12:21:06, seed 41660**. On the integrated Clock
(rebased onto [#1108](https://github.com/aortez/space-wars/pull/1108)),
a survivor of this duel salvages a motor, cuts two boards and
flies them to a tree. The pilot spends the next light shower on
its own moving deck. A second run interrupts the last delivery
and follows the same two boards through six storms.

## From Tanks to the tree

Use 4:3, 24-hour time and automatic events off. Advance one
second every 60 physics ticks, including during events.

1. Preview Tanks. Wait nine seconds after it finishes.
2. Preview light rain. Let the water drain, then preview Evergreen.
3. After ten seconds of growth, preview Falling. Leave the clock
   running. Keep an eye on the left bank.

In the uninterrupted build, the proof burn ends about 57 seconds
after Falling starts. The pilot refits the motor, starts milling
after 67 seconds and steps onto the finished deck after 93 seconds,
at **12:24:45**. Those times help find the action in a replay.
The [test](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft.rs)
waits for the work itself.

The original 75 kg block supplies two 11.25 kg boards and leaves
52.5 kg clamped to the motor. The pilot flies the roof first and
the floor second. Each fastening requires actual footing on the
chosen bough. During the next light shower the test checks support,
balance, both pegs, pooled water 5 cm above the boots and drops
touching the suit. No drops reached the suit, including the boots.

For the [interrupted visit](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft/recovery/showers/visit.rs),
start light rain when the pilot is airborne with the deck and its
boots reach 95 cm above the bank. Follow with light, light, heavy,
light and heavy rain, leaving 87 dry seconds after each drain.
The pilot takes cover on a digit in the first storm, finishes the
house and stays dry inside through the three later light showers.
It leaves for a digit during both downpours. After each dry interval
it stands on the original deck with the roof intact and the motor
still clamped to the pegged mill. No further knockdown occurred.

These runs request the events. The duel supplies the pilot and the
engine. The tree supplies the timber and the builder chooses the
branches, routes and grips. A clock left to schedule its own events
can have a very different visit.

## Why the 12:28 visits changed

We replayed nine previously productive openings on the original
workshop branch and again after integrating the newer Clock. Each
uses the sequence above, with the same seed, reading and weather
on both builds. We checked the pilot and motor **at the end of
Tanks**, before choosing a delay could affect either. For pilots
with a motor we followed up to three minutes from Falling.

| Start | Seed | Original workshop | After integration |
| --- | ---: | --- | --- |
| 12:02:06 | 41660 | Treehouse | No stranded pilot |
| 12:16:06 | 41660 | Treehouse | Motor still loose after three minutes |
| 12:21:06 | 41660 | Treehouse | Treehouse |
| 12:24:06, 12:28:06, 12:38:06, 12:42:06 | 41660 | Four treehouses | Four pilots without a motor |
| 12:50:06 | 41660 | Treehouse | Motor present, pilot lost during Falling |
| 12:28:06 | 3268 | Plank on a digit | Pilot without a motor |

This selection measures how well the old examples travel across
builds. It cannot estimate how often a random visit yields a home
or isolate a single physics change. The timing sweeps in the
[treehouse](spaceling-loft.md) and [mill](spaceling-mill.md)
reports describe the earlier pre-integration development builds;
commit hashes cited in those historical reports record branch
provenance prior to squashing onto `main` rather than reachable
commits on `main`. We kept those results and the local replay
records separate from the new tests.

## What the physical setups isolate

The [bank setups](../../scenarios/clock/src/stranded/tests/wood/step/workshop/bank.rs)
start at the handoff from Tanks. In one setup the pilot and a loose
pod motor start on the east bank. In the other both start on the
west bank. The suit, grip, jetpack, water, tree growth and impacts
run normally. The pilot must still find timber, make a stand and
prove the motor. A storm can interrupt a grip, a loaded flight, a
press on a particular peg or the return to a real support.

- **East bank.** The pilot recovers a washed-away plank, carries
  it to another ledge and adds a cleat and a higher foothold.
  Tests follow the wood through a digit change.
- **West bank.** The tree is available above the flood line.
  To isolate the [ground house](../../scenarios/clock/src/stranded/tests/wood/step/workshop/house.rs),
  clear the pilot's flood reading before the survey and arrange
  real fallen limbs beside the mill. A separate 60 m
  [motor pickup](../../scenarios/clock/src/stranded/tests/wood/step/workshop.rs)
  leads to a bank house with the original block in its roof.
- **Keep or lose the mill.** In [paired floods](../../scenarios/clock/src/stranded/tests/wood/step/workshop/loft/recovery/showers.rs)
  the original deck washes away. Remove only the mill peg once
  the pilot is flying more than 5 m above the bank and the motor
  goes down the drain. With the peg in place the pilot can cut
  a replacement and reuse the roof. The blocked-nozzle case
  adds a loose log after the drain to exercise the pull. The
  repaired deck can still catch a brief trickle at boot level.
- **Early warning.** Add the same 2.5 m column of water in light
  rain, first beyond the launch and then in it. With the surge
  4.5 m from the bough the pilot stays inside. At 2.5 m it
  evacuates while the deck is still dry and returns after the drain.
  The six-storm visit alone would miss this distinction.

## When does loose wood count as a roof?

A plank can rest on a loose wall or hang from a rooted tree. Both
have a path to solid ground. A falling counterweight still touches
its plank for a moment after the wall disappears. Counting that
contact alone let it intercept drops in midair. The
[wall removal test](../../scenarios/clock/src/rain/wood/canopy.rs)
checks that both pieces lose their drop colliders while they are
still touching. They can still displace water when they reach it.

This showed up in the [brace comparison](../../scenarios/clock/src/stranded/tests/wood/step/reuse/brace.rs).
Use 16:9 and seed 6889. Hold the clock at 12:32:50. Start light rain
105 ticks after Tanks and wait 195 ticks after the drain before
growing the tree. After ten seconds, start Falling. Start heavy
rain 81 seconds after the pilot delivers the first step. In the
control, release both joints just before that storm. Wait 32.5
seconds after the drain for the next light shower. Change the
reading to 12:42:50 three seconds before it starts to retire the
upper shelter.

| Lower step | Wet upstairs in heavy rain | Wet in the next shower | On the original step | Dry and balanced under cover |
| --- | ---: | ---: | ---: | ---: |
| Both joints intact | 12.78 s | 2.05 s | 56.68 s | 54.63 s |
| Both released | 12.32 s | 5.83 s | 0 s | 50.63 s |

The last three columns cover the light shower and drain. With
the brace, the pilot spent 0.47 seconds longer wet upstairs and
3.78 seconds less time wet after the upper shelter disappeared.
Requiring a path to ground restored the control to its earlier
739 wet ticks upstairs. The braced run stayed at 767. The
[older comparison](spaceling-joinery.md#the-1232-comparison)
used a different opening.

## Run the checks

The first two commands run the full visits. The third runs the
workshop group, including both visits, the controlled landings
and the paired losses. The next two check the falling counterweight
and the return to the braced step. The last two exercise the shared
tools and [Spaceling Lab](../spaceling-lab.md) separately.

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p scenario-clock --lib two_sawn_boards_make_two_loaded_flights
cargo test --locked --profile ci -p scenario-clock --lib finish_the_interrupted_build_from_combat
cargo test --locked --profile ci -p scenario-clock --lib step::workshop
cargo test --locked --profile ci -p scenario-clock --lib a_counterweight_falling
cargo test --locked --profile ci -p scenario-clock --lib the_builder_can_return_after_the_downpour
cargo test --locked --profile ci -p engine-rapier --lib spaceling::tests::stack
cargo test --locked --profile ci -p scenario-spaceling-lab --lib
```

A working mill is one milestone on the [path to a base](spaceling-base.md).
The pilot still needs a released engine, accessible wood and suitable
supports. The shared tools are available to other scenarios. A
Spacewars pilot has yet to use them to repair a vehicle and depart.
