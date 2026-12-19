# The first test stand

A stranded pilot can recover the auxiliary engine from its escape
pod, fasten it to a block cut from a tree and fire it. The test
succeeds when the same engine and block stay joined to the floor
through half a second of thrust. The pilot must be clear of the
stand and the nozzle must have room to vent. The engine keeps the
rest of its charge.

## Watch the nozzle

Start Clock at 12:28:06 in 24-hour mode at 4:3, seed 3268, with
automatic events off. Advance the reading once every 60 physics ticks.
Preview Tanks and wait for it to finish. After 540 more ticks, preview
light rain. Let the shower drain, preview Evergreen, then preview
Falling after 600 ticks of growth. The [running visit](../../scenarios/clock/src/stranded/tests/wood/step/workshop.rs)
uses only these inputs. No control chooses a tree, places a part or
directs the pilot.

With the tank physics from [a67bfa12](https://github.com/aortez/space-wars/commit/a67bfa1203b489c25615e7ee6647a1bcf980281f),
the engine lands near the middle of the floor's right half. Rain shifts
it a little. Then a falling digit hits it and knocks it nearly three
meters to the left, turning the nozzle to the right.

| Tick | What happens |
| ---: | --- |
| 2,045 | The engine separates as the hills take the open pod down. |
| 7,389 | A digit catches the engine. |
| 8,287 | The pilot cuts a 75 kg block from fallen wood. |
| 8,592 | It begins pegging the delivered block to the floor. |
| 8,652 | It flies back toward the last place it saw its pod. |
| 8,829 | It takes hold of the nozzle. The stand is nearly 20 m away. |
| 9,202 | After walking backward, it lifts the engine over the block. |
| 9,395 | The clamp takes the weight on the right face. The hand opens. |
| 9,531–9,560 | The pilot fires 30 ticks with a clear exhaust path. |

With [the tank changes in #1089](https://github.com/aortez/space-wars/pull/1089/commits/f307f03e46995278e70c0d0ef9fde631917f4e50)
and the same inputs, the nozzle stays on the left. The pilot carries
the engine in front, walks straight to the near face and fires from
the other side. The [controller](../../scenarios/clock/src/stranded/workshop.rs)
uses the angle it sees on arrival to choose its route.

## Bringing both halves home

Try the same opening with seed 41660. The pilot cannot drag a
320 kg branch, so it saws through the wood. Foliage stays with
the tip. The pilot hauls that 245 kg piece about four meters along
the floor and lets it settle.

The [return trip](../../scenarios/clock/src/stranded/scavenging.rs)
starts with a memory of the cut and the ID of the 75 kg block
left behind. The pilot checks its lifting capacity, fuel budget
and clearance over the tip. If it can reach the engine from a
suitable landing, it goes back for the block. If the wood has rolled
too far, it gives up. Here the block lands four meters past the tip. The
pilot pegs it down, retrieves the engine on its third trip and
fires. The tip stays where the pilot put it.

The same problem comes up on #1089 with seed 41647 and a wait of
900 ticks. This time the peg lies just beyond arm's reach. The
pilot steps six centimeters closer and tries again. The [test](../../scenarios/clock/src/stranded/tests/wood/step/workshop.rs)
chooses an opening with a loose engine before any trees grow and
follows the original three bodies through the firing.

## Where the parts come from

- The [pod](../../scenarios/clock/src/events/tanks/pod.rs) weighs
  790 kg including the 37.5 kg engine. The engine sits at its center
  of mass. Both pieces keep the original velocity and spin. The shell
  loses the mass and inertia of the engine, and its open outline lets
  the engine out. A tipped pod or a blocked hatch takes it away. A
  pilot thrown clear without a pod has no engine to collect.
- The pilot remembers the release location and searches with the
  shared hand's sight and reach. It only starts after delivering
  a cut block to the floor in quiet weather. It leaves timber used for
  [shelter](spaceling-salvage.md) in place.
- The [stand](../../crates/engine-rapier/src/spaceling/joinery/stand.rs)
  needs a block resting on the same surface as the pilot. The peg
  takes a second to set. The hand lets the engine swing, then presses
  it against the wood. Both ends of the mounting face must fit within
  1 cm of the wood for 18 consecutive ticks. Fastening preserves the
  pose of each part. The peg and clamp are breakable connections in
  the timber. They cost no separate inventory.
- The [engine](../../crates/engine-rapier/src/thruster.rs) pushes
  along its own axis at 1.8 kN. It has one second of burn time at
  constant mass. The nozzle points up on the stand. Before each
  pulse the shared test checks both joints, steady footing, an empty
  hand, at least 2 m of separation and 1.5 m of clear exhaust path.
  The host clears the casing's applied force after each physics step.

The same [suit and hand](../../crates/engine-rapier/src/spaceling.rs)
carry both loads. The [shared test](../../crates/engine-rapier/src/spaceling/tests/stand.rs)
also runs from either side on tilted, moving ground. Clock supplies
the job, weather and memory. Only Clock currently chooses this job.

## How often it worked

We tried seed 3268 with waits of 0 through 900 ticks in steps of
30 after Tanks. Everything else stayed the same. We watched for
60 seconds from the start of Falling. Each column represents the
same 31 starts. The first two use tank physics from a67bfa12.
In each pair, the first run leaves the engine inside the pod.

| Outcome | Before | With engine | Before on #1089 | With engine on #1089 |
| --- | ---: | ---: | ---: | ---: |
| Delivered wood on the floor | 10 | 5 | 6 | 2 |
| Completed a firing | 0 | 5 | 0 | 2 |
| Pilot died or left before delivering | 13 | 13 | 13 | 13 |

On a67bfa12 the successful waits were 150, 210, 240, 360 and 540
ticks. On #1089 they were 450 and 540. This measures sensitivity
to weather timing in one opening. It gives no estimate of the chance
of a firing in a normal clock run.

Adding the loose part changes how the scene plays out before the
pilot starts building. We replayed both sets with the part present
and the workshop decisions disabled. All 62 first-trip outcomes
matched the runs with decisions enabled. Of the 13 pilots still
present without a delivery here, seven saw no free piece at any
search, four found none at rest, one lacked a clear route and one
was still approaching. The biggest obstacle is getting usable wood
to a site.

We also replayed the [55 earlier openings](spaceling-base.md#how-often-did-the-pilot-find-a-second-site)
with a 180-tick wait. On a67bfa12 none of 21 pods released an
engine. The other 34 pilots had no pod. All 55 first-trip outcomes
matched, including nine digit steps and twelve floor deliveries.
On #1089 two pods released an engine. With seed 1522 at 06:55:50
a floor delivery replaced a digit step, and at 20:50:50 a pilot
left early after failing to find a landing. Neither built a stand.

### A second set of openings

Starting at seed 40000, take the first 96 seeds for which either
side can roll a pod and a stranded ending in the presence of a
winner. Run the same 12:28:06 schedule with a 540-tick wait.
On a67bfa12 the pilots left 48 pods and 10 engines came loose.
On #1089 there were 49 pods and 13 loose engines. Repeat just
the openings with loose engines at waits of 0, 180, 360, 720
and 900 ticks. That gives six visits per engine.

We used this set to develop the return trip. Before it, none of
these pilots fired. With it, seed 41660 fired at 540 and 900 ticks,
and on #1089 seed 41647 fired at 900 ticks.

We replayed all 479 starts above with the engine present, once
with the first version of the controller and once with the return
trip and the small step toward the peg. Every first delivery
matched. Only those three visits changed their later outcome.

### A check with new seeds

With the behavior fixed, take the first 192 qualifying seeds starting
at 50000. Use the same single 540-tick wait for both tank revisions.
For the seed filter, use the Tanks event seed and pair each side's
[ejection and ending rolls](../../scenarios/clock/src/events/tanks/survivor.rs).
Keep the opening if either side rolls a pod and its ending would
strand the pilot with a winner in view. Which side actually loses
and whether the hatch is clear depend on the duel.

| Reached this point | On a67bfa12 | On #1089 |
| --- | ---: | ---: |
| Openings tested | 192 | 192 |
| Stranded pilot with a pod | 98 | 97 |
| Released engine | 25 | 25 |
| Started a wood trip with an engine available | 4 | 3 |
| Delivered wood with an engine available | 2 | 3 |
| Finished the engine test | 0 | 2 |

Of the 25 pilots with a loose engine on a67bfa12, ten died and
eight left for lack of a landing before their first wood trip.
The two deliveries were a 210 kg branch and a 245 kg tip. Neither
pilot brought a bare block to a usable site. On #1089, twelve died
and five left without a landing. Seed 52115 took three trips and
seed 52441 took two. Both fired. Each column uses a selected set
of openings and a scripted sequence of events. A working stand
is rare even under those conditions.

## Checks and limits

Run `spacewars-cli clock state --json` against a running client.
When a pod releases an engine, `stranded.spaceling.workshop` reports
its ID, the chosen timber ID when available, the stage, milliseconds
of burn time left and whether the last step applied thrust. A new
event can stop the job. A lost grip or broken mounting stops it too.
Once the pilot starts pegging the block it allows 30 seconds for
the job. It makes one attempt. When the pilot leaves, the engine and
its fastenings go with it. The wood belongs to the tree and stays
behind.

### Reading the load

The isolated rig reads about 1.82 kN of extra clamp shear during the
burn. A Clock offcut inherits [four extra solver iterations](../../scenarios/clock/src/evergreen/physics.rs).
The [connection load calculation](material-connection-loads.md#limits)
assumes the world's four iterations, while the timber's group takes
eight. In a separate fixed-floor check, asking for zero, two and four
extra iterations gave mean added shear of 1.82, 1.20 and 0.90 kN.
The engine applied the same force each time.

For all twelve successful visits we ran the peg and clamp loads
through the [material law](../../crates/engine-material/src/sustained.rs)
again with twice the reported forces and moments, from attachment
through the last firing tick. The peg takes the resultant force.
The clamp takes axial force. Both take bending moment. Peak stress
reached 84.4% of the peg's limit and 14.0% of the clamp's. Neither
lost strength. Clock still uses the original load readings when
it decides damage.

### What the remaining charge can do

The pilot still has 0.5 seconds at 1.8 kN, enough for 0.9 kN·s of
impulse. In [surface gravity](world-scale.md) this engine can just
support 100 kg including its own mass. The engine and the 75 kg
block together weigh 2.025 kN. A single engine cannot lift the pair
off the ground, even without a rider.

A useful next test would be to move that wood along the floor.
Fired horizontally through the center of mass in free space, the
remaining charge would change the pair's speed by 8 m/s. On the
floor the pilot would need to overcome friction and keep the load
from tipping. The current job ends at the bench test.

## Run the checks

From the repository root, run the shared tests and the Clock visits.

```sh
export RUST_MIN_STACK=16777216
cargo test --locked --profile ci -p engine-rapier --lib thruster::tests
cargo test --locked --profile ci -p engine-rapier --lib spaceling::tests::stand
cargo test --locked --profile ci -p scenario-clock --lib events::tanks::pod
cargo test --locked --profile ci -p scenario-clock --lib step::workshop
```
