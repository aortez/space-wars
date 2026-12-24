# Fracture

Cut the pin above the sandstone bridge and watch the middle of the deck.
It drops about 30 cm before the first crack splits the bridge in two.
Move each support four metres inward and the same bridge stays up.

## Play

Choose **Fracture** after [Under Pressure](quarry-press.md) in the
[Scorched terrain trial](scorched-terrain-trial.md), or launch it directly.

```sh
SPACEWARS_SCORCHED_TRIAL=fracture cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
cargo run --locked --profile ci -p scenario-scorched-earth --example fracture_trial
```

Let the tanks settle. Leave P1 at **5°** and hold **Space** for about a
third of a second. Pulse 19 leaves the pin with five points of strength.
Pulse 20 cuts it. The free deck rests on stone bearings on top of the
piers. They can slide out as the deck bends.

- **Tab + K** or a click on the material cycles through sandstone, clay
  and bedrock on each of four layouts. **T** resets. **V** goes to
  [Fault Lines](quarry-fault-lines.md), where the rock can crack along
  a buried seam and split again on impact.
- Watch the seven lines across the deck. They turn from mint to gold
  under load, then red as the joint loses stiffness. A line disappears
  when the joint breaks. **Peak bend** is the largest angle seen at any
  joint, including later collisions.
- Take P2 with **Tab**. Drive with **A / D**. **J** changes weapons.
  **Left / Right** aim the gun and **Up / Down** change shell speed.

## How far does it bend?

The deck measures 24 by 2 m. Each half-metre cell weighs 0.25 t. The
deck carries four cells of the pin after the standard cut, bringing it
to 49 t. The table gives the greatest sag before the first separation
and how many joints broke in six seconds. Sag measures how far the
middle joint falls below the average height of the two outer joints.

| Deck | Wide, bearings 21.5 m apart | Close, bearings 13.5 m apart | After a 7 m drop onto an anvil |
| --- | --- | --- | --- |
| Sandstone | 30.0 cm, 5 broken | 2.2 cm, none | 5 broken |
| Clay | 58.6 cm, 6 broken | 9.7 cm, none | 6 broken |
| Bedrock | 6.2 cm, none | 0.8 cm, none | 4 broken |

The example uses seed 7 and counts ticks at 60 Hz after 90 settling ticks.
Zero means an event never occurred during the run. The wide sandstone
bridge started to weaken on tick 31. The central joint broke on tick 39.
As the halves fell and collided, four more joints broke on ticks 91, 97,
124 and 146. Impacts chipped 15 cells from the rock. P2 kept 98.36% armor.
Even the close clay bridge lost a little stiffness, but the damage stopped.

**Anvil** puts a narrow stone pillar below the bridge. None of the three
decks weakened during free fall. All three started to crack on contact
at tick 72. The first joint let go on tick 73 in sandstone, 75 in clay
and 74 in bedrock. The stronger spring in bedrock can store more energy
at a smaller angle.

## Can P2 survive?

In **Drop** the bearings and piers are gone. Try switching to P2 the
moment the pin breaks. The example switches on tick 21 and holds the
throttle for 148 ticks from the indicated start. The same sandstone
slab first loaded P2 on tick 97 in all four runs.

| Start driving | P2 position at contact | Broken joints | Result |
| --- | --- | --- | --- |
| Parked | 3.25 m | 5 | Frame buckled on tick 98 |
| Tick 22 | 5.67 m | 6 | Survived |
| Tick 28 | 5.42 m | 4 | Frame buckled on tick 98 |
| Tick 31 | 5.29 m | 3 | Survived |

Moving 2.4 m leaves the tank well under the slab. The first break moves
one joint to the right. The moving tank survives this particular hit.
The barrel and turret are drawn over the rock. The chassis and wheels
carry the load. A crushed tank can still have all its armor.

A separate sweep tried 17 throttle timings on each stone. P2 survived
11 sandstone, 13 clay and 11 bedrock drops. The result is sensitive to
contact position and timing. Starting earlier does not guarantee survival.

## What breaks

This experiment recognizes one intact deck on release. It partitions
the actual terrain into eight 3 m sections and joins neighbouring faces
before the next physics step. Each section inherits the velocity at its
own centre of mass and the angular velocity of the old slab. If the
section bodies cannot all fit, the deck remains a single body.
The experiment adds no rule to ordinary matches.

A spring resists rotation at each face. The solver measures the bend
relative to the angle at assembly. Stored energy is half the bending
stiffness times the squared angle in radians. When the energy per
remaining face area exceeds the threshold, the crack advances through
the thickness in proportion to the excess. Unloading arrests the crack.
An independent cut into either face limits the stiffness by the cube
of the remaining effective height fraction.

| Stone | Stiffness parameter | Threshold (kJ/m²) | Crack speed parameter (m/s) |
| --- | ---: | ---: | ---: |
| Sandstone | 1,100,000 | 16 | 1.6 |
| Clay | 200,000 | 7 | 1.1 |
| Bedrock | 5,000,000 | 105 | 3.0 |

These trial settings hold density fixed. The model represents clay by
greater flexibility and easier chipping. It does not model plastic flow.
The seven possible break locations are fixed. Landing damage and weapons
can still chip individual cells or detach other pieces.

The example reports only the spring energy lost as stiffness decreases.
It excludes damping, chipped rock and tank damage. A break removes the
joint, restoring collision between the pieces without adding an impulse.
The material audit includes the pin, loose grains and fines. The example
checks it every 20 ticks. A separate spinning-body test checks mass,
linear and angular momentum at partition and both velocities at release.
