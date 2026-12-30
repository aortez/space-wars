# Scorched Earth

Choose **scorched-earth** in the launcher, or launch directly:

```sh
cargo run --locked --release -p engine-client -- --scenario scorched-earth --seed 42
```

This first playable slice of [#25](https://github.com/aortez/space-wars/issues/25)
puts two physical tanks on seeded hills with downward gravity. Drive into position,
aim and fire at the opponent, or undermine its footing. The default scripted CPU repositions and
stops to shoot on a five-second cadence when it has stable footing. When a
tank reaches zero health, the guns fall silent. A shell already in flight
can still destroy the winner and turn the result into a draw. **Reset**
starts again on the same hills.

The playable hills start with grass, moss and [breakable pines](#the-pine-duel-323)
where the soil can support them. Set `SPACEWARS_SCORCHED_TRIAL=mixed` to
play the same hills without trees.

![Angular dirt after repeated shell impacts on the Picade](screenshots/scorched-earth/picade-angular-impact.png)

The [terrain trial](scorched-terrain-trial.md) is a separate local experiment.
It compares the same impact on a bank, a ridge, an overhang and a split bank.
In [Valley](terrain-building-rounds.md) you can fire soil to build a hill
and then test it against explosive rounds. In [Dam](spillway.md) you can
fill a reservoir, shoot through the bank and watch the current reach a tank.
[Washout](washout.md) lets the current erode the bank and deposit soil.
In [Mud Run](mud-run.md), wheels churn wet deposits and rubble displaces water.
In [Ruts and slides](ruts.md), spinning wheels excavate the bed and
soaked banks collapse under their own weight.
In [Quarry](quarry.md), a cutting laser can sever a support and drop
a ledge onto the tank below. Switch on [Breaking Point](quarry-stress.md)
and a partial cut can start a crack that spreads after the laser stops.
In [The Cascade](quarry-cascade.md), the falling rock can smash through
another shelf or break its support under the weight of the debris.
In [Flooded Quarry](flooded-quarry.md), drop the slab into a reservoir.
The surge can wash away the lip and bring down a wall behind the other tank.
In [The Seam](quarry-seam.md), a shell opens a path for water to reach
a clay support. Try driving the tank on top toward the support before
the sandstone shelf falls.
In [Under Pressure](quarry-press.md), cut a pin to drop a sandstone
block onto P2. Compare what happens to its armor and its frame.
In [Fracture](quarry-fracture.md), cut a bridge loose and see whether
it can carry its own weight. Try a shorter span or a harder stone.
In [Fault Lines](quarry-fault-lines.md), shoot the underside of the ledge.
Flip the clay seam, hit the scar twice or drop the rock on a stone spur.
In [The Fallen Bridge](quarry-fallen-bridge.md), topple a spire across
a ravine and drive the other tank over it.
In [Demolition](quarry-demolition.md), take out a post beneath six
levels of stone. See whether the rubble leaves room for the other tank.

## Living hills in ordinary duels (#312)

Play either tank or turn on **Demo**. Look for the short, dark green
strips beside the upright grass. Each of the three starting grass patches
gets a pair of moss cushions if there's room on exposed ground. Watch
the wheels flatten a patch or a shell tear it away. After a win or draw,
loose dirt still falls, wrecks still press down and surviving plants keep
growing.

Grass shares three growth actions per simulated second across the field,
including rooting clippings and germinating seeds. Moss has one chance
to spread every four seconds. Both species share space, light and a limit
of 64 plant tissues.

For the moss and seed examples below, start with Angular dirt and the
treeless mixed bed. Press **V** for **Demo**, then **R** to start both
CPUs together.

```sh
SPACEWARS_SCORCHED_TRIAL=mixed cargo run --locked -p engine-client -- \
  --scenario scorched-earth --seed 19 --config-dir "$(mktemp -d)"
```

### The last patch of moss (#318)

On seed **19**, watch the teal tank roll over the first mat. A grass
seed sprouts near the middle ridge ten seconds in. A blast wipes out
the middle mat, but some grass survives. Teal wins with 55 health.
Keep watching the right hill. At second 25 the surviving strip grows
one cushion longer. The two destroyed mats stay gone. Switching dirt
shapes can change the fight.

On seed **455** both tanks die. The last mat still spreads at second 45.
See the [duel screenshots and measurements](design/scorched-moss-qualification.md)
for both outcomes and the grass-only comparison.

Pause freezes the field. Selecting a tank or toggling **Demo** on the hills
keeps the current plants. **Reset**, **R** and the pause menu restart
restore the original dirt and starting stores for the current setup.
The firing ranges, driving courses and other terrain experiments use
their own layouts. Returning to the duel plants fresh hills.

In a controlled Round duel on seed 309, we isolated the middle patch's
last grass root and shoot before firing. The shot killed both, along with
the seedling's root and three moss cushions. Without moss the seedling
had already grown a shoot and runner, which also died. In both cases
the parent patch stayed empty for three simulated minutes after the
fight while other grass survived. Only Reset brought that patch back.
The [original grass checks](design/scorched-grass-qualification.md)
use the earlier preset without clipping recovery, seeds or moss.

### Grass seeds under fire

On seed **12** with `mixed`, press **V** for **Demo**, then **R**. Watch
the far right patch. With Angular dirt, a seed starts soaking at second 8. At
second 9 moss grows across the opening the new blade needs. Soaking
stops. Try the same shot sequence without moss to see that seed sprout.
The comparison works on both Round and Angular dirt.

```sh
SPACEWARS_SCORCHED_TRIAL=grass-only cargo run --locked -p engine-client -- \
  --scenario scorched-earth --seed 12 --config-dir "$(mktemp -d)"
```

Six seconds in, a golden seed arcs to the left. It finds moist soil at
seconds 8, 9 and 10 and grows a root on the third reading. At second 12
a second seed falls to the right, where existing roots occupy the site.
Look for two new blades on the left as the flowering shoot bends and
browns. That shoot retires at second 22.

Run `spacewars-cli status` and look under `scorched_grass` to follow the
new plant. The `seeds` report tracks the head, the loose seed's age and
stores, offspring and expirations.

Clock and Scorched use the [same seed rules](plants.md#grass-seeds-218).
In Clock, the resident soil stays alive through the Tanks event. The
duel's temporary hills start bare and shade the floor. A seed already on
the floor can sprout through that shade. In standalone Scorched, the hills
themselves support the plants. A blast can destroy the flowering shoot
before release. Once released, the seed carries its own reserves and takes
no direct blast damage. Losing the dirt beneath it or blocking its blade
resets the soak. It can wait up to 96 plant ticks on its original support.

### When a clipping takes root (#353)

Try **Angular** dirt on seed **455**. Switch on **Demo** with **V**, then
press **R**. Watch the patch just to the left of the orange tank.

```sh
SPACEWARS_SCORCHED_TRIAL=rooting cargo run --locked -p engine-client -- \
  --scenario scorched-earth --seed 455 --config-dir "$(mktemp -d)"
```

Around 18 seconds a shell cuts a crater through the patch. A tiny amber
runner drops into it. At 21 seconds it turns green as it grows a root.
It can draw water again, but has spent its last energy and has no leaf
to replace it. Other clippings can land there too. Only one owns the site.
The [replay and measurements](design/scorched-grass-rooting.md) follow the
same runner on both dirt shapes.

In manual play and Demo, a live runner or root needs half a second of
steady contact, room in the dirt and enough reserves to grow a root.
A shoot alone cannot take root. A patch that stays in its own soil can
keep growing while the soil moves. Growth continues after the last shot.
The walkthrough uses `SPACEWARS_SCORCHED_TRIAL=rooting` to isolate
clipping recovery from seed dispersal. To disable both, set
`SPACEWARS_SCORCHED_TRIAL=established` before launching the duel.

## The pine duel (#323)

```sh
cargo run --locked -p engine-client -- \
  --scenario scorched-earth --seed 19 --config-dir "$(mktemp -d)"
```

Drive, aim and fire immediately. A trunk can stop the tank. Back up for
a higher arc, or fire into the lower branches to open a lane.
Wood stops the shell, but its burst can still reach a nearby tank.

If the front wheel climbs a trunk, reverse as the nose rises. Holding
the throttle can flip the tank. A loose branch can catch between the wheels.
Try nudging forward and then reversing again. A tank that rolls onto
its roof needs outside help.

For a repeatable duel, turn on **Demo** with **V** and press **R** to
restart both crews together. Watch the second and third shells. Each hits
the pine nearest its own gun. The broken crowns come down and the next
rounds clear them. **Wood hits** counts rounds stopped by wood. **Breaks**
counts snapped joints, including breaks as the pieces land. **Root grips**
counts live connections to dirt, including grips on moving pieces.

Select a tank or switch Demo on or off to take over mid-fight. Pause
freezes the scene. After the result the trees keep growing or dying and
the fallen wood stays on the field. **Reset** and **Dirt shape** rebuild
the hill with the selected preset. **J** still opens the barrage.

Repeat with `SPACEWARS_SCORCHED_TRIAL=mixed` for grass and moss alone.
`SPACEWARS_SCORCHED_TRIAL=pines` explicitly selects the default client duel.
The headless scenario keeps the treeless bed for comparisons. Clock uses
the same driving rules on its temporary bare hills.
See the [driving comparison and original device results](design/scorched-pine-duel.md).

## Two pines on the hills (#320)

```sh
SPACEWARS_SCORCHED_TRIAL=evergreen cargo run --locked -p engine-client -- \
  --scenario scorched-earth --seed 320 --config-dir "$(mktemp -d)"
```

Watch the grass between the trees turn amber. The lower branches cast
shade on three blades and two moss cushions. Look up as the pines shed
some of their own shaded needles. The gold dots below ground show which
roots still grip the dirt. **Limb load** shows the most heavily loaded
wood joint as a percentage of its safe load. **Growth energy** adds up
the energy the trees have spent on growth. **Bed in shade** counts the
grass and moss receivers that lost some sunlight at the last reading.

Drive either tank with the guns parked. **Reset** restores the original
trees and hill. **Dirt shape** switches between Angular and Round.
Use `SPACEWARS_SCORCHED_TRIAL=evergreen-round` to start on Round dirt.
**J** arms the tanks. Press it again to leave for the barrage scene.
The playable duel uses these same trees on its ordinary hills.

### Cut the ground away (#321)

On seed 320, watch the left pine and use the right one for comparison.
Press **K**, the east face button or **Cut bank** at about three seconds.
Five grips go with the excavated dirt. The remaining 23 still hold the
bank while the trunk rocks. Press **K** again or choose **Undercut** to
dig out the rest. **Reset** lets you try a different interval between cuts.
With one pine the cuts target its hill. With no pines the button is idle.

The four readings now follow just the pine above the cut. Gold marks a
grip on the hill and mint marks a grip on moving dirt. **On debris**
counts both solid pieces and loose grains. **Pulled free** counts roots
that have lost their grip and remain on the plate. **Wood breaks**
counts separated joints. A tree can grow new roots or prune an exposed
tip, so the first three counts can change even after the dirt stops moving.

The two cuts span a six-meter trench. Only the newly loosened grains get
an impulse. The fixed-step test cuts at 3 and 6 seconds. The left pine
falls across the bank on both dirt shapes. All its grips pull free and
all 54 pieces of wood remain in the world. The right pine keeps all
28 grips. A different cut time can leave a leaning pine caught on debris.

A grip follows the same half-meter cell through a crop, a split, a loose
grain and a deposit. The solver transfers the loaded joint before the old
body retires. When a grain packs into a new cell, only the dirt end moves
by the packing offset. A refused cut moves nothing. A severed grip stays
gone even if the dirt returns. Only new growth paid for by living tissue
in eligible soil makes a new grip. Dead wood can hold a load but cannot
take up water or pass reserves between living sections.

### Live fire in the pines (#322)

Start the evergreen trial on seed 320. Let the tanks settle for three
seconds, then choose **Live fire**, press **J** or use the left shoulder
button. Keep the first tank at **26° and 36 m/s**. Choose **Fire**, press
**Space** or use the bottom face button. Watch the lower left branch,
then the trunk as the weight above the break comes down. Try **Reset**
and six taps of **Aim +** after arming to hit the upper trunk at 44°.
You can also cut the bank before arming, or use **K** while armed.

The strip shows the last hard hit, broken wood joints, pieces of foliage
lost to weapons and remaining grips across both trees. In
`scorched_grass.evergreen`, `last_hit` pairs the target kind with the
shot ID. `weapon_work` and `contact_work` count irreversible work in wood,
`crown_work` counts work in sprays and cones, and `push_energy` counts
the burst energy spent moving wood. These totals reset with the scene.

The tank, trunk and branches stop a round on their colliders. A round
can tear through sprays and cones on the way. The [same cannon](#armor-and-shells)
divides a single payload by the directions the recipients fill at the
burst. Each wood segment keeps its own body and material through a break.
The duel settles contact work first, then shell work and pushes, then
releases spent joints before changing the ground. The next bending load
sees only the capacity left in that section. A later collision can spend
energy from the actual motion of a falling piece.

With either dirt shape the first shot hit a limb at (−9.49, 1.54) m.
It broke 24 joints and stripped six pieces of foliage. The wood took
3,758 kJ of irreversible work and the crown took 0.54 kJ. The burst spent
52.39 kJ pushing 37 distinct wood bodies. The 44° shot hit the trunk at
(−7.74, 9.68) m and broke 16 joints. At 20° the crater transferred one
grip to a loose grain. With capacity for only one grain, the hill kept
all 28 grips and the same shot still did the same damage.

**A low branch can bring the burst closer.** The comparison placed a
tank under the crown near x = −13 m. At 26° the round passed above it,
struck wood and left it at 95.35% health. The armor absorbed 1,587 kJ
and the tank's push cost 18.73 kJ. On the same hill with grass and moss
alone, the round hit the far slope at (35, −7.25) m. The target kept all its health.

#### What a falling pine does to a tank

The seed-320 tests release the whole 37.82 t uprooted pine sideways
from rest, with its base 12.5 m above and 6 m to the right of the tank.
In five seconds the sprung tank moved 0.93 m down the slope. The pine
broke 11 joints. The fastest wood contact closed at 11.56 m/s. The old
rigid hull barely moved, six joints broke and the fastest contact closed
at 9.53 m/s. Both tanks retained **100% health**. The rigid hull is a
contact fixture using the geometry from before #766. Play uses sprung
wheels throughout.

For a repeatable comparison, release one 2 × 1 m trunk section 12.5 m
above the chassis center. Its mass is 2.40 t, inertia 1.00 t·m² and
fracture capacity 440 kJ. Mass and inertia in those units are 27.29 and
24.74 for the chassis, 2.87 and 0.606 for each wheel and 38.80 and 45.23
for the old hull. All the patches below span 2 m into the screen. The
plate is 0.20 m deep and the wood deforms over the patch width. The
[reference materials](design/material-damage.md) yield at 5,500 kPa for
wood and 20,000 kPa for armor.

| Contact | Closing m/s | Patch m | Effective t | Available kJ | Peak kPa | Wood loss kJ | Armor loss kJ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Gentle first touch | 1.54 | 0.250 | 1.016 | 1.21 | 2,498 | 0 | 0 |
| Gravity drop, chassis | 11.98 | 0.250 | 1.029 | 73.84 | 5,854 | 72.99 | 0 |
| Gravity drop, rigid hull | 11.41 | 0.250 | 1.156 | 75.20 | 5,861 | 74.34 | 0 |
| Return onto rigid hull | 12.62 | 0.250 | 0.770 | 61.34 | 5,790 | 60.50 | 0 |
| Severe blow, chassis | 68.21 | 0.612 | 2.077 | 4,833 | 8,812 | 440 | 0 |
| Same blow, wheel | 136.65 | 0.325 | 1.327 | 12,390 | 21,378 | 0 | 183.44 |

Both stock and reference wheel settings gave the same results. The
gravity drop depressed the chassis 7.6 cm and left 83.41% of the wood
capacity. Resting weight caused no continuing loss. In the severe test
the section started corner first at 155 m/s. The wheel patch exceeded
the armor limit by 6.9% and left the tank at **99.46%**. For comparison,
a cannon round fired straight down at 25 m/s from 6 m above that tank
cost it 12,858 kJ of armor and left **62.30%**.

Run the range and drop checks with
`cargo test --locked -p scenario-scorched-earth --lib evergreen::tests::fire -- --nocapture`.

### Where the trees fit

The trial plants the usual grass and moss first. A separate seeded search
tries one site on each half of the hill, favoring a crown over grass.
The trunks start at least 15 m apart and 9.5 m from the tanks horizontally.
The muzzle needs 7.5 m of horizontal clearance. The search checks every
root against real dirt and leaves occupied sites alone. A slope can take
the trunk foot one extra half-meter cell down.

The placement test samples seeds 0 through 990 in steps of ten, plus 19,
309 and the maximum unsigned 64-bit seed. The terrain, tanks and starting
grass and moss matched the controls in all 206 comparisons across the two
dirt shapes. The test checks the actual wood boxes for intersections.

A separate run advanced seeds 0 through 999 for one second each. On each
dirt shape, 822 fields admitted both trees, 177 admitted one and one
admitted neither. Try **640** for a single pine and **995** for two
skipped sites. No tree lost a grip or broke a limb during that first
second. Over five minutes on seed 320, each pine kept its 54 wood
segments and 28 grips and spent 233 energy on growth.

### What the trial owns

Each pine imports the shared [Garden Lab conifer](garden-lab.md#the-saved-conifer-229)
at age 600 with 28 roots, 54 wood segments, 36 needle sprays and one cone. It brings
6,422 nutrient units, 6,326 water and 6,326 energy once. The tree lattice
has one-meter spacing. Each root samples its own tracked dirt cell.
The root plate has mass and finite grips on the bodies carrying that dirt.
Wood hinges and grips carry the load in the duel's normal gravity, with
no settling script.

Every 60 physics steps, the tree and ground cover share one overhead light
reading. Wood casts a solid shadow. A needle spray passes 60% of the light
through its disk. The ground cover takes the first turn at free space.
Each tree then pays for upkeep and growth from its own stores and current
intake. Inspect `scorched_grass.evergreen` in `spacewars-cli status` for
placement misses, stores, intake, costs, loads and deferred growth.

| Budget | Per tree | Two trees plus the existing bed |
| --- | ---: | ---: |
| Tissue slots | 195 | 454 including 64 for grass and moss |
| Organism slots | 97 | 202 including 8 for the bed |
| Wood bodies | 96 | 192 plus two root plates |
| Wood hinges and root grips | 96 + 35 | 262 |
| Sprays and cones | 64 | 128 |
| Light receivers per second | 64 tips + 64 probes | 320 including the bed |

Each tree reserves an organism slot for every possible broken hinge.
The species limits a single tree to 160 tissues. Retained wood and its
foliage count against their limits even after the tissue dies or falls.
New growth waits when a limit is full. The trial admits no new trees
from cones. It keeps the latest readings and running totals. Leaving
the hills or resetting releases the whole scene.

## Grass and moss trial (#316)

```sh
SPACEWARS_SCORCHED_TRIAL=moss cargo run --locked -p engine-client -- \
  --scenario scorched-earth --seed 21 --config-dir "$(mktemp -d)"
```

Watch the low green tufts in the three soil views. The top strip enlarges
the moss patch nearest the selected tank. Each gold bar marks a sunlit
cushion and each blue bar a shaded one. New growth gets its first reading
a second later. A mint line marks the corresponding soil view.

On Angular hills, wait eight seconds, then hold **Drive right** for about
two seconds. Watch the first patch turn teal under the tank. The cushions
still draw water and nutrients from their contact with the ground. Back
away to see the light return. **Switch** selects the other tank, **Reset**
repeats the seed and **Dirt shape** switches between Angular and Round.
Use `SPACEWARS_SCORCHED_TRIAL=moss-round` to start on Round hills.

The guns stay parked until you choose **Live fire**. **Cut hills** lifts
two planted slabs and breaks one apart in flight. The bottom views follow
the plants. The field count includes moss on individual grains and moss
buried under dirt. A loose cushion has lost its supporting material.
Use **Reset** between experiments. The trial isolates surface growth.
In an ordinary duel, grass can also flower and clippings can take root.

### Moss on the crater rim (#317)

```sh
SPACEWARS_SCORCHED_TRIAL=moss-round cargo run --locked -p engine-client -- \
  --scenario scorched-earth --seed 108 --config-dir "$(mktemp -d)"
```

Choose **Live fire** and press **Fire** once when the timer reads 1 or
2 seconds. Leave Tank 1 at 22° and 36 m/s. The shell cuts the middle
hill. In the enlarged view, dots mark dirt knocked loose by the impact.
Look for two green cushions on the left rim. At 5 seconds a gold pointer
marks the third cushion, just to their right. It grew into a space the
shell cleared. Firing before the tank settles sends the shot much farther
and leaves a bare crater.

To see growth on a moving slab, use Round hills with seed 309. Choose
**Cut hills** about half a second after the timer reaches 4 seconds.
Watch the middle slab grow a third cushion as the right slab scatters
into grains.

The [surface and damage checks](plants.md#moss-under-fire-317) cover both
dirt shapes and explain how a patch can survive a hit.

## Living hills trial (#309)

Start a quiet hill field with working tanks and three small patches of grass.
Both tanks hold fire until you choose **Live fire**. This view adds enlarged
panels for inspecting the same grass that grows during an ordinary duel.

```sh
SPACEWARS_SCORCHED_TRIAL=grass-angular cargo run --locked -p engine-client -- \
  --scenario scorched-earth --seed 309 --config-dir "$(mktemp -d)"
```

Watch the gold runners spread between pale roots in the three enlarged views.
Drive the first tank left for about 1½ seconds with **A**, **Left**, the
D-pad or **Drive left**. Park above the grass until a shoot turns amber,
then back away. Each shoot tracks its own light deficit even when its
neighbors feed it. **Switch** or a tap of **Tab** transfers control.
**Reset** repeats the seed. **Dirt shape** switches between Angular and
Round. To start on Round hills, set
`SPACEWARS_SCORCHED_TRIAL=grass-round`.

### What the trial measures

The trial uses the [shared grass policy](plants.md#grass-policy-211) and the
same established patch as Spacewars. The ordinary hills, gravity and tanks
are already in place when a separate seeded stream picks one starting column
in each third of the field. The search checks each interior column at most
once. It needs a three-cell dirt shelf with air above, one open side for
spread, and a center at least 4 m horizontally from either hull center and
3 m from either muzzle. A failed search leaves that part of the hill bare.

- Each patch starts 1.5 m across with three 1 m shoots, three roots and
  two runners on the existing 0.5 m grid. It brings 84 units each of
  nutrients, water and energy once. The maximum spread is four cells from
  the origin on each axis, with 64 tissues across the field.
- Grass follows the dirt that supports it through cuts and landings. Every
  60 steps (one simulated second), roots in
  registered Scorched dirt offer up to 16 nutrients and 16 water each.
  World-up sunlight supplies up to eight energy per unit of shoot size.
  Each living shoot receives one fresh visibility query against the hill,
  tanks and opaque plant footprints. Pauses, rendering and inspection
  advance neither the sample nor the ledger.
- Each second, a root or runner pays one unit of each resource per size.
  Shoots pay one nutrient, two water and two energy per size. Each patch
  can propose one growth action. A runner costs two of each resource,
  a size-two root six and a new size-one shoot four. Occupied space blocks
  new shoots. Shade has a 60-second grace period, then costs the affected
  shoot one health per second. Moving the blocker lets it recover.

The `scorched_grass` entry in `spacewars-cli status` reports placement
attempts and refusals, patch origins, tissue cells, root contact and uptake,
sunlight and first blocker, reserves, health, growth decisions and costs.
On both shapes, seeds 0, 1, 7, 17, 42, 309 and 991 each placed all three
patches. Seed 309 grew three runners on the first tick. With both tanks
parked, both shapes reached 25 absorbing roots and 17 sunlit shoots at
second 16. In the single-shoot cover test, lifting the cover after
61 seconds restored full health at second 62. Keeping it in place killed
that shoot at second 160 while its lit neighbors survived.

### Grass in flight (#310)

Start the trial above with seed 309, leave both tanks parked for 16 seconds,
then choose **Cut hills** (**K** or the right face button). The left patch
stays on the hill. The middle patch rides a rotating slab. Half a second
after launch the right slab breaks into grains. Some roots travel with
individual grains. The last close-up follows the loose shoots as they land,
lose color and disappear over the next three minutes. **Reset** repeats the
experiment.

The cuts use the same terrain edits and deposition as a duel. A rejected cut
leaves the plants untouched. A committed cut maps the dirt at each root,
runner and shoot foot into the new body. Each tissue keeps its identity,
health and stores. Connections across separate pieces break, so one piece
cannot feed another. A root can still draw water and nutrients from a moving
piece of dirt. The whole field shares one sunlight sample per second, and
each original patch still gets at most one growth action per second.

A loose clipping inherits the speed and spin of the point it left.
The [shared clipping code](../crates/engine-rapier/src/grass/clipping.rs)
tracks one point per connected group under gravity. Landing lets it rest on
a surface. It cannot support a tank, draw from the soil or grow new roots.
After 60 seconds of shortage it loses one health per second. Dead tissue
remains visible for five seconds before cleanup.

In the fixed-step test, cutting at second 16 on either dirt shape preserved
all 64 tissues through both cuts. Fourteen connections broke. Ten seconds
after launch, all seven loose groups had landed and nine attachments had
returned to the hill with deposited dirt. The `transfer` section of
`scorched_grass` reports these changes, including any tissue crushed by
burial and resources lost.

### Live fire (#311)

Start the same trial on seed 309. Choose **Live fire** or press **J** or
the left shoulder button. Both guns start at 22° and 36 m/s. You control
one tank at a time and the other stays parked. **Tab** switches tanks.
The arrow keys and D-pad adjust aim and power again. Drive with **A** and
**D** or the left stick. **Reset** returns to the quiet trial so you can
try **Cut hills** on the same ground.

1. Leave the sights alone. When the clock reads 16 s, tap **Space** or
   the bottom face button. Watch the middle panel. The shell cuts through
   the grass and bursts on the hill. All six shoots die, but seven roots
   survive underground.
2. At 21 s hold **A** for about 1.7 seconds. The wheels crush the five
   shoots on the left. At 25 s hold **D** for about 2.5 seconds to back
   away. Watch for green shoots in both panels over the next ten seconds.
   A shoot costs four units of water, four of nutrients and four of
   energy. A patch that loses its last living root cannot replace its shoots.

The gold totals count individual shoots, runners and roots lost to each
cause. On both dirt shapes, the shell cut nine tissues and its blast killed
three more. The wheels crushed five. Broken shoots leave brown stubble for
five seconds. The `hits` and `damage` fields of `scorched_grass` report
weapon losses, material work and the stores lost with the damaged tissue.

Scorched and Spacewars share the [plant damage rules](plants.md#driving-and-shooting-through-grass-302).
The shell can cut exposed tissue up to its first solid hit. Soil shields
buried roots and runners. A crown at an open face presents a 0.1 m radius
target. If there is no room for more loose dirt, the blast still does
damage and the ground stays put. Tank impacts and steady wheel loads both
act on the shoots. Enabling damage with the tank already parked over the
left patch crushed two shoots in one step. Holding it there for another
second cost the plant nothing more. Grass provides no support, armor or
rolling resistance.

The inspection and live fire trials keep the original clipping behavior.
Return to the [ordinary duel](#when-a-clipping-takes-root-353) to see
loose runners take root.

## Saved tank pilots

Scorched Earth reads the [Clock tank library](design/clock-tanks-brain.md)
at launch. With a compatible saved pilot, select **Neural** on the
bottom-right button to fight it. Press **V** to watch both tanks fight.
**NN** and the pilot's name appear above a neural tank. **Tab** trades
places with the other pilot in solo play. Joining with a second controller
gives both tanks to players.

**Mix** adds scripted opponents to the pool. **Neural** picks only saved
pilots. With one saved brain, each tank gets its own memory. With several,
the two seats get consecutive pilots in name order. **R** repeats the
pairing on the same hills with fresh memories. A different seed changes
the starting point in the roster. **CPU stationary** also stops neural
driving while leaving aim, power and fire under the pilot's control.

Clock's **Scripted** setting hides **Mix** and **Neural** unless a named
brain or environment override enables them. With `--config-dir DIR`,
both games read saved brains from `DIR/training/creature-brains`. To pick
a specific saved brain for both games, set `SPACEWARS_CLOCK_TANK_BRAIN` to its slug.
Use `neural` for the full roster or `scripted` to disable saved pilots.
With no compatible `tank_polar_v3` brains, the original six CPU choices
remain available. Courses, terrain trials and plant experiments keep
their usual controls.

## Controls

| Action | Keyboard | Controller |
| --- | --- | --- |
| Drive left / right | A / D; hold Tab + Left / Right | Left stick; hold left face + horizontal D-pad |
| Lower / raise elevation | Left / Right | D-pad left / right, right-stick X |
| Lower / raise power | Down / Up, S / W | D-pad down / up, right-stick Y |
| Fire (hold to repeat) | Space | Bottom face, right trigger |
| Take control of the other tank | Tap and release Tab | Tap and release left face |
| Toggle Demo (CPU controls both tanks) | V | Right shoulder |
| Switch Angular / Round dirt and reset | T | Top face |
| Toggle surface collapse; strength in bank/drop, physics in hillside/roof | K | Right face |
| Cycle duel / barrage / bank / low drop / high drop / hillside / roof / driving courses | J | Left shoulder |
| Open / leave bank test | Tab + T | Hold left + top face |
| Cycle combined physics; strength only in bank/drop | Tab + K | Hold left + right face |
| Reset current setup | R | On-screen Reset |
| Pause | Esc | Start |

Hold the on-screen **Drive left/right** buttons to move; releasing, dragging off,
or cancelling the pointer stops the command. **CPU drive ON / CPU stationary**
switches between local repositioning and the retained stationary aiming policy.
Every playable and scripted scene uses the shared sprung-wheel tank.
The other on-screen controls adjust aim/power, fire, select a tank, toggle Demo,
switch dirt, and reset. **Reset** retains the current dirt shape
and Demo, CPU driving, collapse, scene and strength choices. Camera framing fits the entire battlefield in landscape and
narrow windows. The host provides the normal launcher, pause, and renderer controls.

**Drive course** opens the flat baseline and cycles through step, slope, trench,
and rubble, then returns to the duel. **J / left shoulder** also advances these
courses after Roof. **V / right shoulder** switches CPU/manual driving; **R**
restarts the current course. The far tank stays parked, selection stays on the
test tank, and firing is disabled. Dirt and physics comparisons retain their
existing controls.

In the playable courses, **Goal driver** travels to the flag and stops. Click
that driver button to cycle **Goal driver → CPU stationary → Range driver**.
Range driver retains the normal combat repositioning policy. The HUD shows the
goal's current action, actual/desired speed and used retries. Changing driver
or switching to manual preserves the goal's history; Reset starts a fresh run.

**Angular** is the initial dirt choice. **Demo** controls both tanks with the
selected pilots. The default scripted pilot is **Learning + move**. The
bottom-right button cycles **Sweep → Learning → Learning + move → Learning + dodge →
Plotting + move → Plotting + dodge** and adds **Mix → Neural** when
saved pilots are available. Each change restarts the same seed for comparison.
The headless default retains the original seeded sweep.
The tanks fire by the engine's shared tank cannon (`engine_rapier::cannon`),
and Scorched is the testbed for its rules. Power is muzzle speed, 12–48 world
units/s, and a host's wider field raises the top power with the square root of
its width. Elevation ranges from 5° to 85° above the horizontal. A cannon
reloads for 1.25 seconds after each shot. Scripted pilots wait five seconds
between shots and stagger their first shots. Taking over a tank keeps any
remaining cannon reload and drops the script's extra wait. At most 8 shells fly at once, 4 of them from one tank, and a shell
expires after 10 seconds. A shell starts where something stands in the barrel
and passes through its own tank for its first 8 ticks. The barrel holds its
aim as the hull turns, so it moves as its pivot does, and the shell leaves
with the velocity the hull gives the pivot, its spin as well as its motion.

## Armor and shells

A living tank's health is the integrity of one armor region, on a 0 to 100 scale.
Scorched, Clock and Spacewars take that region from `engine_rapier::tank`.
The hull and both wheels draw on its 34,109 capacity. The
[armor comparison](design/material-sources.md#spacewars-bodies) records
how much longer Spacewars' previous armor lasted.
Shells charge it through the [material laws](design/material-damage.md) as
[weapon sources](design/material-sources.md#scorched-tanks), which replaced
the rule of `42 × (1 − d / 6)` health within six units of a tank's middle in
[#331](https://github.com/aortez/space-wars/issues/331). Each shell is the
cannon's round: a kinetic part, its mass of 0.25 at its launch speed, and a
payload of 30,500 that does most of a hit's harm.

- A shell that strikes a tank charges that tank's armor once. The impact is
  measured from the shell's velocity and the tank's motion, but the round is
  light: at 48 u/s its kinetic part carries under 1% of its payload's energy,
  so a hit costs about the same however hard it was fired. A shell that
  strikes terrain or loose dirt charges nothing, and its energy is reported as
  unmodeled.
- The shell then bursts a shell's radius off the surface it struck, never
  inside a tank. Its payload reaches the circles standing in for each tank
  within 5 units of their surface. Each tank's share is the directions it
  fills, so one burst never gives out more than its payload. Terrain neither
  takes a share nor shields a tank.
- The burst digs its crater and throws loose dirt where the shell struck, and
  pushes each tank's hull from where it bursts: outward, at up to 4 u/s,
  falling off to nothing 6 units out. A tank's push comes out of its share of
  the payload.
- Arming after eight ticks, the shell limits, self-damage, the out-of-world
  rule and a host's retirement work as before.

A tank's contacts charge the same armor, as
[Armor and contacts](#armor-and-contacts) describes.

The calibration keeps the cost of a direct hit at about a third of a tank, so
a tank falls to the third or fourth. Damage depends on where a shell lands and
hardly on how hard. These are shells dropped from 6 units above the settled
seed-42 tanks, or fired at them from 6 units up and 6 to the left, at the
speed given, in health lost. Beside the shared round is the heavier one the
tanks fired before it, of mass 7 with a payload of 28,000:

| Shell | Rigid tracks | Sprung wheels | Rigid, mass 7 | Sprung, mass 7 |
| --- | --- | --- | --- | --- |
| On top at 15 / 25 / 35 / 48 u/s | 34.2 / 34.3 / 34.5 / 34.7 | 34.4 / 34.5 / 34.7 / 34.9 | 33.4 / 35.5 / 38.6 / 44.2 | 33.4 / 35.3 / 38.2 / 43.2 |
| On top 1.5 units right of its middle at 25 / 35 u/s | 23.1 / 23.2 | 23.1 / 23.2 | 24.3 / 26.6 | 23.8 / 25.7 |
| On top 1.5 units left of its middle at 25 / 35 u/s | 23.1 / 23.2 | 22.8 / 22.8 | 24.3 / 26.6 | 21.1 / 21.3 |
| At 45° at 25 / 35 u/s | 26.7 / 30.4 | 22.1 / 26.9 | 26.7 / 31.4 | 21.3 / 26.5 |
| On the ground 2.5 units from the tank's middle, at 25 u/s | 13.0 | 16.2 | 11.9 | 14.8 |
| 3 units | 9.3 | 11.6 | 8.5 | 10.6 |
| 4 units | 6.0 | 7.4 | 5.5 | 6.8 |
| 5 units | 4.5 | 5.4 | 4.1 | 5.0 |
| 6 units | 3.5 | 4.3 | 3.2 | 3.9 |
| 7 units | 0 | 0 | 0 | 0 |

A burst near a tank's end or off its side sees less of the tank than one on
its top, so it does less. The heavier round's hits rose with its speed, by
about a third from 15 to 48 u/s; the shared round's cost the same to within a
point. Its larger payload costs a near miss about a tenth more. The rule the
armor replaced cost 38 to 39 for a direct hit and fell to nothing 6 units
from a tank's middle. The reach is measured to a tank's surface, so a burst
beside a tank still costs a few points out to about 7 units from its middle,
while one above it reaches only 5.6 units over its middle. The armor tests
pin these bands: direct hits cost 28 to 40, at the cannon's lowest and highest
power within a point of each other, a tank falls to the third or fourth, and
near misses cost less the farther they land, with nothing past the reach.

### Calibration review, 2026-11-15

The runs compare the old rule, as of 811b8dd0 on main, against this armor.
They are kept locally in `scorched-calibration-20261115`, with their harnesses
and a table of every measurement. The hills move only with `seed % 1000`, so
consecutive seeds give nearly the same hills; the surveys below spread their
seeds across that range.

- The fixed-tank aiming lab (`scorched_aim_lab --bot calibrated`, all four
  cases and both shapes) finds its first useful learned shot exactly as before
  and as in the 2026-10-11 table: Flat 2, Uphill 1, Downhill 4, Ridge 2. A
  kill takes one more shot on Flat and Downhill. Uphill's shots strike near the
  target's far end and cost 25 each against 31, so it falls to the fifth.
- The bots' tests pass unchanged, among them a useful solution within four
  shots on flat ground and the retained relocation and correction checkpoints.
  Two observation hashes moved because health differs.
- Ordinary duels, 32 per policy (seeds 1, 62, …, 916 on both shapes), run
  longer to the first kill: Sweep at a median of 32 s against 27 s, Reactive
  at 36 s against 31 s. Shots passing within a unit of the target cost a
  median of 31–33 against 36–37, and those passing 2.5 to 4 units away 6–8
  against 13–15.
- Clock's Tanks event, 24 fights on Clock seeds 1, 42, …, 944 at 5:3, still
  ends every fight in a kill inside its 60-second window: at a median of
  18.6 s against 17.1 s, the longest at 28.5 s against 23.5 s.
- The relocation lab, over seeds 42, 77, 7, 4099, 202, 271, 512 and 1001 on
  both shapes for the first two opportunities, finds 16 checkpoints at the
  same tick as before, where every continuation makes the same decision.
  Angular 77 keeps its useful shot after 5.05 s against 15.0 s for the
  destination move. Two checkpoints come earlier, three appear only with the
  armor, and eleven searches find none either way. Damage totals differ, as
  expected.

### Shared round review, 2026-11-27

The tanks of Scorched Earth and the Clock share one round, which Spacewars'
tanks will fire too
([#239](https://github.com/aortez/space-wars/issues/239)). The runs compare
the round the tanks fired before against the shared one. They are kept
locally in `shared-round-20261127`, with the temporary probes and the summary
scripts that made them.

The payload is set so that a direct hit costs what it did, over the hits
Scorched's own CPUs land. Ordinary duels, 32 per policy and shape (seeds 1,
32, …, 962, rigid tracks, each to its first kill), list every shell that
strikes a tank without killing it, at a median of 27 u/s. These cost 28.56 on
average with the round before, and 27.15, 27.66, 28.11 and 28.54 with
payloads of 29,000, 29,500, 30,000 and 30,500. Near misses cost 7.7 on
average against 7.3. Every duel still ends in a kill, the first at these
medians:

| First kill | Angular dirt | Round dirt | Angular dirt, mass 7 | Round dirt, mass 7 |
| --- | --- | --- | --- | --- |
| Sweep | 32.5 s | 33.3 s | 32.7 s | 32.9 s |
| Learning + move | 31.9 s | 33.3 s | 32.7 s | 35.5 s |
| Plotting + move | 18.4 s | 21.8 s | 22.0 s | 22.0 s |

Plotting + move's duels end sooner on average, at 19.9 and 20.9 s against
21.1 and 21.3. Its medians are sensitive to the payload: with 30,000, they
are 21.7 and 22.6 s.

Clock's Tanks event, 24 fights on Clock seeds 1, 42, …, 944 at 5:3 and 24 at
4:3, lasts about as long. At 5:3, 22 fights end in a kill, as before, at a
median of 24.7 s against 23.8. Seed 493 now ends in a kill, at 55.1 s the
longest, against 49.6 before, and seed 452 now runs to the end of the window,
where the healthier tank wins, as 83 does with either round. At 4:3 every
fight ends in a kill, at a median of 22.7 s against 22.6. The CPUs dodge about
as well: 50 of the 64 shells dodged at 5:3 and 31 of 44 at 4:3 cost the
dodging tank less than 10, against 43 of 57 and 33 of 48.

### Physical cannon rounds, 2026-12-17

Scorched Earth and Clock Tanks now fly cannon rounds as physics bodies through
`engine_rapier::world::weapon::Weapons`
([#765](https://github.com/aortez/space-wars/issues/765)), replacing the
post-step ray-flight loop. Each flying round carries its weight as a pre-step
impulse (`PhysicsWorld::carry_weight`) so its trajectory stays exact symplectic
Euler independent of solver iterations or island merging, uses soft CCD with
swept speculative-contact pruning (`SpeculativeSweep`) so rounds stop on
surfaces without ghost corner snags, transfers real momentum to struck bodies,
and can collide with other rounds midair. Clock's digit face uses a reserved
solver-surface bit (`ROUND_SURFACE` excluded from non-round colliders) so
rounds burst on the face and knock cells loose without blocking tanks, dirt,
wreck or spacelings. When two CPU rounds intercept each other midair, the
later-firing CPU shifts its reload by half a cycle and plotted follow-up shots
bias toward the upper or lower quarter of the reaching band so opposing CPUs do
not lock into symmetric midair stalemates.

Across the same 192 Scorched Earth CPU duels (32 per policy and shape, seeds 1,
32, …, 962, rigid tracks, each to its first kill), every duel ends in a kill
with zero refused or unpriced contact batches:

| First kill | Angular dirt | Round dirt |
| --- | --- | --- |
| Sweep | 37.6 s | 35.4 s |
| Learning + move | 32.3 s | 32.3 s |
| Plotting + move | 24.8 s | 23.3 s |

Across 881 non-lethal direct hits (median impact speed 28.9 u/s), direct hits
cost 27.55 health on average and 759 near misses cost 6.83.

Across the 48 Clock Tanks fights (seeds 1, 42, …, 944): every fight ends in a
kill at both aspects—24/24 at 4:3 with a median of 24.0 s (max 58.5 s) and
24/24 at 5:3 with a median of 31.4 s (max 60.1 s). On this development
workstation (`--profile ci`, single-threaded), Clock step time during combat
shows no measurable median overhead from rounds in flight: 178 µs median
(648 µs p95) with shells in flight vs 178 µs (632 µs p95) without at 4:3, and
225 µs (960 µs p95) vs 240 µs (1,052 µs p95) at 5:3. Hardware Pi timing on
`sw-picade` has not yet been re-measured.

## Armor and contacts

A tank's contacts charge its armor through the engine's
[contact charges](design/material-contact-charges.md#scorched-host-331). After
each step they price every new impact between two bound surfaces, from the
motion the bodies brought into it, and each tank's armor absorbs the work the
law consumed there. Pricing moves nothing, so Rapier still decides the bounce.

- **Surfaces.** A tank's hull and wheels are its armor, plate 0.2 deep. A hull
  meets others with a corner of radius 0.5, about that of the rigid hull's
  chamfered ends, and a wheel with its own radius, 0.65. The bank has rock
  behind it as deep as needed. A loose clump has only its own mass of rock.
- **The ground gives first.** Rock yields at half the armor's stress, so it
  takes the work of settling, resting, driving and a landing on a hull's face
  or on a sprung tank's wheels. A wheel, of mass 2.9, strikes rock for
  nothing up to 21 u/s, which is a 12-unit drop.
- **What costs a tank.**
  - A surface as strong as its armor, which is the other tank's. Nothing
    softer yields first there, so two hulls that meet corner to corner are
    charged from a closing speed of about 1 u/s.
  - A blow on one corner of a rigid hull with the tank's weight behind it. A
    corner's patch on flat rock is 0.25 wide, a twelfth of the hull's face.
    The rock there takes 390 of energy before the plate yields, which is the
    rigid tank's whole mass, 38.8, at 4.5 u/s.
- **What doesn't charge armor.**
  - Supports, the steady loads of resting and driving.
  - Loose dirt, which has no region. A grain's mass is 0.25, and as rock it
    would have to strike a hull at 56 u/s to cost it anything. A burst throws
    dirt at 16 u/s at most, and in the probe, which bound every grain, dirt
    cost no tank anything in 96 duels and 48 of Clock's fights. With every
    grain bound, capture added about 15% to a duel's step, against about 3%
    without.
  - Shells. They fly as physics bodies through `Weapons` and charge armor as
    weapon sources (unbound to contact capture), so no hit is counted twice. A
    round's kinetic impact transfers real momentum on top of the burst's push,
    while the burst's push on a tank comes out of the tank's share of the
    payload, so what a pushed tank then strikes is priced from motion the
    payload paid for.
- **Listing.** `contacts()` lists the tanks' new impacts in the step just
  taken: the two entities, which is a tank, the closing speed, the energy and
  the work each armor took. `contact_diagnostics()` counts the batches and
  bindings the world refused and the impacts left unpriced.

These are the seed-42 tanks on the flat course, in health lost:

| Contact | Rigid tracks | Sprung wheels |
| --- | --- | --- |
| Settling from spawn, then resting 10 s | 0 | 0 |
| Driving any of the five courses to its flag | 0 | 0 |
| Ten drops of half a unit | 0 | 0 |
| Dropped level from 1 to 10 units | 0 | 0 |
| Dropped level from 15 to 30 units | 0 | 0 to 0.3 |
| Tilted 17° and dropped 2.5 units onto one corner | 0.7 | |
| Thrown into the other at 8 u/s, each | 1.2 | 0.1 |
| Nose to nose at a closing 1.6 / 3.3 / 5.2 u/s, each | 0.01 / 0.09 / 0.24 | |
| A trunk of mass 3.6 dropped on the roof from 2 to 20 units | 0 | 0 |

- A level hull spreads its landing over the rock under its face, and loses
  nothing from any height tried, wherever it comes down.
- A sprung tank's wheels land on their own mass, for nothing from up to 12
  units. From higher, a wheel's landing is priced by how many of the
  terrain's pieces its points reach within the step, and that goes by where
  it comes down and how fast. Dropped from 15 units at ten places a twentieth
  of a unit apart, the tank lost 0, 0.2 or 0.3. From 20 and from 30 units it
  lost nothing at any of them.
- What a harder fall costs can also come after the bounce. Dropped from 30
  units, the sprung tank came down again on a corner 1.5 s later and lost
  1.1.
- How hard a thrown tank hits depends on how the hulls meet. Thrown at 12 and
  16 u/s, the same tank lands a glancing blow that costs each 0.2 to 0.4.
- The trunk is a host's wood: it yields from 2 units and breaks from 10, and
  a sprung tank dips up to 0.11 on its springs under it.

The law's price for the rigid tank's whole mass on one corner is the most a
landing can cost it:

| Landing at, u/s | 4 | 5 | 6 | 8 | 12 | 13.5 | 19.2 | 27 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Health | 0 | 0.2 | 0.6 | 1.5 | 4.2 | 5.6 | 11.9 | 24 |

Drops of 5, 10 and 20 units land at about 13.5, 19 and 27 u/s. Few landings
cost that much. A hull that lands level, or tilted so that more of it arrives
within the step, is priced across what arrives, and the rock under the wider
patch takes the work.

### Crushing

A sprung tank can lose its frame with armor to spare. Watch the dark
creases run down the hull on either side of the turret as it weakens.
Once the frame fails, both springs let go, the hull drops between the
wheels and the tank loses the fight. The old rigid comparison hull has
no suspension or separate frame.

In the flat-course test a detached 32 tonne clump strikes at 30 m/s.
On the ground the frame buckles and the plate stays intact. Ten metres
up, the same hit sends the tank down more than three metres in 0.2 s
with both frame and plate intact. If the clump follows it down, the tank
buckles as it lands. Move the clump aside and the frame survives the
landing. On the ground a slow strike at 4 m/s leaves the frame intact.

[Clock](clock.md#tanks) and [Spacewars](tank-boarding.md) use the same
[load and work limits](design/material-contact-charges.md#tank-frames).
The six 60 s CPU replays with footing on, seeds 7, 42 and 91 on both
round and angular dirt, matched the runs before the change.

### Contact review, 2026-11-25

The runs are kept locally in `contact-probe-331-20261124`, with the probe that
priced the same contacts against other grounds.

- **Duels.** 96 CPU duels to the first kill: 24 seeds each of the sweep and
  of Clock's fights at Scorched's range, whose CPUs plot or learn, drive and
  dodge, on both gears.
  - Sprung tanks lost nothing to their 2,729 contacts.
  - Rigid tanks lost 0.1 health to their 782, all of it one tank's in one
    impact: a hull corner on the terrain at 5.1 u/s with the tank's weight
    behind it.
  - 30 of the sprung tanks' impacts went unpriced because their budget did
    not converge, the fastest at 6 u/s. No batch or binding was refused.
  - Each duel but that one ends tick for tick as it does in a world that
    captures no contacts.
- **Cost.** On the Pi (`sw-picade`, kiosk running, load 2 to 3), over 6 duels
  of each kind on each gear, a step of 2.3 to 3.4 ms gains 0.09 to 0.10 ms, 3
  to 4%. Capture takes 62 to 82 µs of that, binding 10 to 13 and pricing 4 to
  7. Capture visits every pair of colliders in contact, bound or not. On the
  workstation, with other jobs loading it, the three add 1 to 5% to a step.
- **The ground.** The probe priced every tank impact against four grounds. A
  ground strong enough to make falls cost charges routine bumps more:

  | Ground, by its strength against the armor's | Rigid, 24 dodging duels | Rigid, 10-unit drop | Sprung, 24 dodging duels |
  | --- | --- | --- | --- |
  | Soil, a twentieth | 0 | 0 | 0 |
  | Rock, half | 1.3 | 0 | 0 |
  | Packed earth, the same | 16.1 | 0.7 | 0.2 |
  | A floor that never gives | 92 | 18.5 | 2.4 |

  Those are health lost in all with a hull corner of radius 0.2. The floor
  also charged a rigid tank 3.9 for settling from spawn. So the ground stays
  rock, and the rigid hull's corner is 0.5, which takes rock's 1.3 to 0.1.
- **Speeds.** Of the 6,828 tank impacts in the probe's own 96 duels, loose
  dirt's included, one closed faster than 12 u/s. In Clock's fights the
  fastest was 10.5 u/s with loose dirt and Clock's own bodies bound, and
  6.6 u/s on the terrain.
- **Falls.** A fall costs only what its landing's impacts do: nothing on a
  hull's face, and little or nothing on a sprung tank's wheels. A sprung
  tank's springs take up to a 2-unit drop and bottom out from 5, but only its
  wheels meet the ground, a sixth of its mass. Pricing falls would take a
  rule of its own on the hull's whole mass, and none is in place.

## CPU aiming and hit reaction

The first pass for [#199](https://github.com/aortez/space-wars/issues/199) learns
from real shells. A coarse, flat-ground power estimate starts a 50° arc. Clean
short/long observations adjust power in 2.5-unit steps; a valid bracket narrows
by bisection. A hill or blocked barrel raises the arc by 10°, up to 80°. An actual
damaging shot passing within 2.5 units of the target establishes a useful
solution. Weak splash damage alone does not stop calibration. These are initial
playtesting thresholds, not a guarantee of a hit within a fixed number of shots.
The bracket, its steps and its cap are the cannon's own
(`engine_rapier::cannon::bracket`), so that tanks elsewhere range by the same
rules. Scorched supplies the flat-ground estimate and says how each shell fell.

Each launch retains its owner, actual muzzle/velocity, angle/power, tank poses
and shot ID. A bounded flight observation records closest approach and crossing
height at the target's original X. Movement exceeding 1.5 units during flight
invalidates a static-target correction. Collisions, leaving the arena and the
ten-second shell lifetime all release the pending-shot gate. The last 64 shot
outcomes are retained for inspection, including actual damage and miss reason.
Learning has no hidden simulated trial shots or deliberately forced opening
misses.

Moving either tank more than one unit, or changing the shooter's pitch by more
than 8°, clears the local bracket/confidence while retaining the learned power
scale. Unrelated terrain edits do not reset learning. Intervening terrain is
reassessed through observed obstructions; this first pass does not forecast a
new trajectory through every terrain change. Changing ground can therefore
cost another ranging shot even with previously acquired aim.

**Learning + move** adds the agreed incoming-hit preference. A recent enemy hit
(within three seconds) while aim is uncertain can select a destination two or
2.5 units away in either direction. Existing route and native support checks
still apply. Each candidate's three-unit footprint must be continuous fixed
terrain, with predicted pitch at most 18°, profile deviation at most 0.35 units,
and an unobstructed estimated barrel position. The footprint fits within the
existing four-unit route lookahead. Candidates may stand up to 6 units closer
than the firing range or 8 units farther, 12–40 units by default; scoring
prefers level, smooth ground within the range.
No suitable option means continuing the firing policy. Self damage and
unattributed lab blasts do not trigger this preference.

A retained travel goal handles the move, with a four-second deadline. Its end
starts a ten-second relocation cooldown, and another shot must be fired before
another reactive move is permitted. Repeated hits do not renew the deadline or
retry budget. The controller explicitly defers firing during relocation, then
brakes and resumes calibration. CPU stationary disables movement without
blocking shots. Labels above CPU tanks expose ranging, watching a shot, acquired
aim and relocation. Manual/Demo changes preserve history; Reset or changing the
bot comparison policy starts a new match and clears it.

Before accepting a relocation, a recent, untried power correction can earn one
shot first. It must come from an actual calibrated short/long result observed
within three seconds, still apply to the current firing geometry, and change
power. The tank must have support, a clear barrel and its next scheduled shot
due within four seconds. A shell already in flight is not a new correction.
This preference is considered only when there is an otherwise suitable move.

The tank brakes for that correction without changing its shot schedule. It has
four seconds to launch and six seconds total to observe the result. Changed
geometry, lost support, a blocked barrel or an invalidated correction ends the
preference early. Further hits cannot extend it or queue an automatic move when
it ends. Normal range/footing and hit decisions resume afterward. The same shot
observation cannot earn another preference, and a new one cannot start within
ten seconds of the previous start. Diagnostics retain the evidence shot ID,
protected shot ID, deadlines, end reason and geometry; the HUD shows `try
correction` or `watching correction` while active.

The destination estimate is not a promise that moving will reduce incoming
damage: terrain can change en route, and moving can cost a useful aim correction.
Diagnostics retain the last move's origin, destination, end position, exact
start/end ticks, and reason (`arrived`, `blocked ground`, `no support`, `stalled`,
or `deadline`). An ended attempt is not counted as an arrival.

The physics, weapons, ordinary five-second CPU shot interval, range driver and
footing checks remain shared. Waiting for an outstanding shot, or for a plot, can
extend the interval. Bank/Drop/Hillside/Roof/Barrage and driving courses retain
their scripts; the learned and plotted policies are only used in ordinary duels.

Reproduce a controlled comparison with fixed tanks and the actual shell/blast
path (cases: `flat`, `uphill`, `downhill`, `ridge`, `wall`; `duel` uses normal moving
tanks):

```sh
cargo +1.89.0 run --locked --profile ci -p scenario-scorched-earth \
  --example scorched_aim_lab -- --case ridge --shape angular --bot calibrated --replay
cargo +1.89.0 run --locked --profile ci -p scenario-scorched-earth \
  --example scorched_benchmark -- --seed 42 --shape round --seconds 45 \
  --cpu-driving --cpu-footing --bot reactive --replay
```

Both runners accept `--bot sweep|calibrated|reactive|plotted`. The aiming lab emits
per-shot results and per-second controller/pose traces; the benchmark keeps
observations and replay outside its update timer. A normal duel is not an
isolated timing measurement of the controller: different shots change the dirt,
contacts and battle duration. General route planning and difficulty levels are
not part of this first pass.

Compare one real incoming-hit opportunity from identical physics and controller
history, including shots already in flight:

```sh
cargo +1.89.0 run --locked --profile ci -p scenario-scorched-earth \
  --example scorched_relocation_lab -- --seed 42 --shape angular \
  --opportunity 1 --seconds 20 --replay
```

The four continuations decline the move, use the original three-unit selector,
use the retained destination selector without correction priority, or use the
current policy. A retained original-policy prefix preserves the checkpoint
while the candidate changes. The opponent keeps that same policy in every
continuation. Later reactive moves by the subject are suppressed in every arm
for this diagnostic window; ordinary range/footing,
aim learning, shot scheduling and physical motion remain enabled. This isolates
one decision, rather than comparing freshly initialized controllers or forcing
the control tank to remain at a fixed position.

The report includes candidate rejection reasons, movement termination, damage,
travel, shots and half-second traces. Time to the next useful shot counts only
shots launched after the fork; an old in-flight hit cannot masquerade as aim
reacquisition. Runs stop at match end or the requested horizon and report their
actual duration. `--opportunity` selects a later eligible hit with an original
route; `--search-seconds` bounds the search. Missing opportunities are reported
without synthetic hits or resets. `--cohesion weak|strong` enables the matching
destruction preset. Ordinary full-policy duels remain a separate integration
check because these diagnostic continuations suppress subsequent subject moves.

### First aiming review, 2026-10-11

Source identities and results (`docs/data/tank-aiming-20261011.json`, in git history), with
complete commands, shot records and traces (`docs/data/tank-aiming-traces-20261011.json.gz`, in git history),
record 74 replay-checked desktop runs. Their damage predates the armor of
#331; the [calibration review](#calibration-review-2026-11-15) reran the
fixed-tank cases. All material audits passed. All 36 retained
driving/destruction benchmarks keep their previous observation hashes with
Sweep selected. The new matrix adds 18 ordinary policy comparisons, four
reactive Weak/Strong destruction runs, and 16 fixed-tank aiming comparisons.

| Fixed-tank case | First useful learned shot, Round / Angular |
| --- | --- |
| Flat | 2 / 2 |
| Uphill | 1 / 1 |
| Downhill | 4 / 4 |
| Ridge | 2 / 2 |

The ridge response changes from 50° to 60° after the first blocked shot; it
retains the successful arc rather than cycling back through the hill. Flat
ground corrects power from 28 to 25.5. Downhill keeps correcting a weak splash
instead of treating it as solved aim. The uphill initial estimate happens to
work; learning does not force a miss. The sweep already hits on its first shot
in several fixtures, so these results establish acquisition and retention, not
a universal improvement in first-shot accuracy or match win rate.

Six of ten reactive ordinary/destruction runs start a relocation, with eleven
attempts total. An attempt ending does not guarantee that it reached its goal:
changed support or the deadline can end it. Separate regression cases establish
actual movement, resumed firing, no-safe-route fallback, reliable-aim hold,
repeated-hit bounds and driving-toggle behavior.

The 70 scenario tests, client test suite, formatting and strict scenario Clippy
pass. The rendered launch/pause/restart check passes in both renderers on a
temporary Xvfb display. An initial direct-desktop run missed short inputs while
the window advanced slowly in the background; no gameplay or test assertion was
weakened for the successful virtual-display run. Device frame pacing and broader
bot difficulty tuning remain separate follow-ups.

### Relocation comparison, 2026-10-11

Source identities and comparison results (`docs/data/tank-relocation-20261011.json`, in git history)
and the complete source patch, commands and traces (`docs/data/tank-relocation-traces-20261011.json.gz`, in git history)
retain 98 replay-checked commands. Their damage predates the armor of #331: 36 bounded opportunity searches, 36 existing
driving/destruction benchmarks, 18 ordinary Reactive duels and eight stationary
calibration checks. All 36 retained observation hashes and all eight stationary
shot histories match the earlier captures. All material audits pass. The 74
scenario tests, four Scorched Earth client checks, formatting, strict scenario
Clippy and desktop client build pass.

The searches find 21 eligible checkpoints across both dirt shapes and the
Off/Weak/Strong destruction settings. The original selector attempts all 21:
11 arrive, eight stop on obstructed ground and two lose support. The candidate
declines ten destinations and attempts 11: nine arrive, one stops on obstructed
ground and one loses support. The ten initial checkpoints retain exactly the
same prefix hashes and complete control/reference continuations as the capture
made before tuning destination selection.

Destination reliability improves, but the tactical comparison remains mixed.
Against continuing to aim, the candidate takes over one health point less damage
in three cases, more in three, and stays within one point in 15. These are
correlated diagnostic cases, not a win-rate sample. Both branch duration and
remaining health limit the damage totals. Angular seed 42's first opportunity
reaches a shorter nearby patch and produces a useful new shot after 4.73 seconds,
versus 9.55 seconds for continuing to aim. Angular seed 77 is a counterexample:
moving reaches its destination but delays a useful shot from 4.98 to 15 seconds
and the tank loses the continuation. These traces preserve a concrete follow-up:
weigh the value of the next aim correction when deciding whether to relocate.
No change to shot cadence, native driving physics or retry budgets is included
in this destination pass. No new Pi timing qualification is claimed.

### Correction priority review, 2026-10-12

Source identities and results (`docs/data/tank-shot-priority-20261012.json`, in git history), with the
complete source patch, commands and traces (`docs/data/tank-shot-priority-traces-20261012.json.gz`, in git history),
retain 134 replay-checked commands: 60 opportunity searches, 36 existing
driving/destruction benchmarks, 30 ordinary Reactive duels and eight stationary
calibration runs. All material audits pass. All 36 retained physics observation
hashes and all eight stationary calibration reports match the previous pass.
The 78 scenario tests, four Scorched Earth client tests, formatting, strict
scenario Clippy and desktop client build pass.

The searches retain all 21 earlier checkpoints and find 13 more across the new
seeds 202, 271, 512, 1001, 4099 and 9001, using both dirt shapes. Every earlier
checkpoint hash and complete continue-aiming, original-move and destination-move
continuation is preserved. Of the 34 eligible checkpoints, correction priority
activates three times. The other 31 current-policy continuations exactly match
the destination selector without this preference.

| Case / subject | Protected correction ends | Next useful new shot: destination / current |
| --- | --- | --- |
| Angular 77 / left tank | Useful hit after 5.05 s | 15.00 s / 5.05 s |
| Angular 7 / right tank | Correction invalidated after 0.70 s | 9.48 s / 9.48 s |
| Round 4099 / left tank | Support lost after 2.97 s | None before defeat / 5.07 s |

In Angular 77, the tank fires at its unchanged scheduled time, 3.15 seconds
after the checkpoint. Braking preserves the correction, and the tank wins the
continuation with 53.7 health instead of losing after moving. Continuing normal
aiming without this braking preference is also successful, with a useful shot
after 4.98 seconds and 47.4 health remaining. This addresses the captured
relocation regression without making the weapon fire sooner.

The two early cancellations do not protect a launch: ordinary behavior resumes.
Angular 7 subsequently wins its continuation with 11.4 health, but takes more
damage than the destination control, which is still running at the 20-second
horizon. Round 4099 still loses despite landing a useful shot. The ordinary
full-policy duels retain these same three priority end reasons; they remain
separate integration runs because the diagnostic arms suppress later subject
relocations. The new search seeds were not used to tune the thresholds, but
some seeds produce identical courses; these correlated cases do not establish
a match win-rate improvement.

The added regression checks cover the actual scheduled launch and hit,
cloning during its flight, repeated hits with no launch, changed target geometry,
new barrel obstruction, driving toggles and a late observation. Deadlines and
evidence reuse remain bounded. This pass changes the decision between moving
and trying a correction; native driving, terrain physics and shot cadence are
unchanged. No new Pi timing qualification is claimed.

## Plotted aim

**Plotting + move**, for [#675](https://github.com/aortez/space-wars/issues/675),
can fire through an opening, such as a gap between Clock digits. Unlike
Learning, it does not range with real shots. Before each shot it traces a trial
shell for each whole degree from 10° to 80° through the current world, flying
it along the same symplectic-Euler swept-ball path a carried round follows. Each trial's power is the one
whose arc from the muzzle passes through the target's center, counting the
tank's own motion as a launch does. A trial ends where it strikes something,
where a shell would expire or leave the arena, or half a second after it should
have passed the target.

A trial reaches the target when it strikes the tank or bursts within 1.5 units
of its center. An opening shows up as a band of neighboring elevations that
reach, and the tank fires the middle of the widest band, which leaves the most
room on either side. With no band it fires the trial that bursts nearest the
target. It never fires a trial whose barrel is blocked or whose shell would
fall back on its own tank. With nothing it can fire, it waits and plots again a
second later.

A plot begins a second before the next shot is due, once the tank's last shell
has landed and—when driving is enabled—the hull has settled (`speed < 0.6` and
`spin < 0.35`). It begins again if the tank moves more than a unit, tilts more
than 8°, or its barrel pivot's velocity shifts by more than 0.5 u/s. A full plot
is about 10,000 rays. At most 512 are cast in a tick, so a plot takes about 20
ticks, and the shot waits for it. Each arc leaves the barrel as the hull carried
it when the plot began; when hull lift gives two positive launch speeds to a
target above the barrel, the solver picks one within the cannon's power limits
(preferring the shorter flight when both fit). Firing keeps the plotted
elevation and aims its power at where the target is then, from where the tank is
then and as its hull carries the barrel then. That is the plotted power when
neither tank has moved and the hull carries the barrel as it did when the plot
began; waiting for a settled hull and restarting on pivot-velocity drift keeps
fired arcs close to the arcs the plot actually traced. A plotted tank learns
nothing from its shots.

It moves after enemy hits as Learning + move does, except that it counts as
confident while its last plot found an arc that reaches. With a plotted hit it
stays and fires back; without one it may move. Besides the shared labels, the
label above the tank shows `plotting`, `plotted hit`, `plotted near miss`, `no
plotted shot` or `waiting to plot`. Clock's Tanks event sends it in against
itself or against Learning + move ([Tanks](clock.md#tanks)).

The aiming lab's `wall` case shuts the fixed tanks in a dirt room, divided
halfway by a wall with one window, so the window is the only way through.
Plotting fires through it; Learning's shells strike the wall:

| Plotting + move: through the window | Learning: into the wall |
| --- | --- |
| ![A plotted shell passing through the window in the wall](screenshots/scorched-earth/plotted-800x480-wall-plotting.png) | ![Learning's first shell bursting on the wall above the window](screenshots/scorched-earth/plotted-800x480-wall-learning.png) |

In an ordinary duel both tanks plot, then both shells fly:

| Both tanks have plotted a hit | Both shells in the air |
| --- | --- |
| ![Two plotted tanks labelled plotted hit, waiting to fire](screenshots/scorched-earth/plotted-800x480-duel-aimed.png) | ![Two shells in flight between tanks labelled watching shot](screenshots/scorched-earth/plotted-800x480-duel-crossing.png) |

These are display-free captures through the client's raster renderer and native
text overlay, not device screenshots. Regenerate them with
`SPACEWARS_SCORCHED_ARTIFACTS=<dir> cargo test --locked --profile ci -p engine-client plotted_shots_and_labels`.

### Plotted aim review, 2026-11-22

The runs are kept locally in `target/scorched-plotted-675/`, with the temporary
survey example and summary script that made them.

- The fixed-tank aiming lab (`scorched_aim_lab --bot plotted`, all four cases
  and both shapes) makes a useful hit with the first shot in every case. Learning
  needs 2, 1, 4 and 2 on Flat, Uphill, Downhill and Ridge. Plotting kills in
  three shots on Flat, Downhill and Ridge and four Uphill, against Learning's
  five, five, six and four. Over the ridge it lobs at 68°.
- In the `wall` case, Plotting's first shot goes through the window, at the
  middle of the band of arcs that reach, and so does every later one: it kills
  in four shots. Learning's shells strike the wall at 50°, 60° and 70°, then
  the roof at 80°, and do no damage in 30 s. The room has outer walls so that
  the dirt above the window stays joined to the ground. Without them, the
  first blast splits that dirt off as a loose body, and it falls into the
  window. With no opening at all, Plotting fires the burst nearest the target.
  On every aiming-lab terrain the plotted shell lands where its trial did.
- Ordinary duels, 32 per pairing (seeds 1, 62, …, 916 on both shapes, sprung
  wheels and footing, each to its first kill): Learning + move against itself
  reaches its first kill at a median of 36.8 s, close to the calibration
  review's 36 s.
  Plotting + move against itself does at 22.5 s, the longest at 26.4 s. Against
  Learning + move, Plotting wins 60 of 64, on either side, at a median of 22.5
  to 23.9 s.
- Every one of Plotting's 120 misses in those duels was a target that moved
  more than 1.5 units during the flight. The tanks start 54 units apart and
  drive closer between shots while beyond 32. Tank 0 may fire at once and tank
  1 only after 5 s, so tank 0's first shells fly at a tank still closing in. As
  tank 0, Plotting makes useful hits with 60–65% of its shots; as tank 1, with
  91–98%. Run shot by shot in the aiming lab's duel case, tank 0's first shot
  missed in all 32 mirror duels, and 57 of the 63 misses were a tank's first or
  second shot.
- A full plot took 0.19 ms on this workstation, about 20 ns a ray, in the
  standalone world's 16 to 20 colliders. It has not been timed on a Pi.

## CPU dodging

**Learning + dodge** and **Plotting + dodge**, for
[#677](https://github.com/aortez/space-wars/issues/677), answer a hit with a
dodge instead of the move after a hit. A hit shows that the other tank has the
range, so its next shell is likely to land close. A quarter second after that
shell is fired, the hit tank flies it on through the world, as fired shells fly
but passing through its own hull, to find where it will burst. A burst more than
6.9 units from the tank's middle, the blast's 5-unit reach past the end of the
hull, cannot hurt it, and the tank lets the shell fly. Otherwise it drives away
from the burst until it is out of reach or the shell lands, and waits where it
stopped until the shell lands. A burst within half a unit of its middle may be
left either way, toward the shooter first. A shell aimed at the tank's middle
flies on past it, so the tank usually dodges toward the shooter, under the
shell.

A dodge keeps to ground the drive check accepts, but only the ground it will
cross: it stops short of a drop or a step, leaving room to brake, and ignores
the ground beyond. It stays inside the field and within the distances a moving
CPU accepts, 6 units closer than its firing range and 8 farther. A tank that
cannot drive 2 units, or as far as it needs when that is less, stays and fires.
While it dodges it holds its own shot, and its label reads `dodging`. Any damage
from the other tank is a hit, so a dodged shell whose blast still catches the
tank earns a dodge from the next one. Only the CPUs that move after a hit can
dodge instead; Sweep and Learning do neither. `ScorchedConfig::cpu_dodging`
turns dodging on for each tank, and `scorched_benchmark --cpu-driving --dodge`
for both.

In a duel of two Plotting + dodge tanks, the right tank's shell hits the left
one, which dodges the next shell by driving under it. The shell bursts behind
it and costs it 7.5 health:

| The hit | Dodging the next shell | The dodged shell's burst |
| --- | --- | --- |
| ![The right tank's shell bursting on the left tank](screenshots/scorched-earth/dodge-800x480-hit.png) | ![The left tank, labelled dodging, driving toward the right tank under its next shell](screenshots/scorched-earth/dodge-800x480-dodging.png) | ![The shell bursting behind the left tank](screenshots/scorched-earth/dodge-800x480-missed.png) |

Each picture keeps the shooter's shell as a trail from its launch. Regenerate
them with
`SPACEWARS_SCORCHED_ARTIFACTS=<dir> cargo test --locked --profile ci -p engine-client a_dodging_tank`;
a relative `<dir>` is taken from the client crate's directory.

### Dodging review, 2026-11-22

The runs are kept locally in `target/scorched-dodge-677/`, with the temporary
survey example and summary scripts that made them. Each pairing ran 32 ordinary
duels: seeds 0 to 15 on both shapes, with sprung wheels and footing, each to
its first kill, which came within 120 s in every duel.

- Plotting + move against itself: tank 1 wins 25 of 32, since tank 0's first
  shells fly at a tank still closing in, and the first kill comes at a median
  18.5 s. When one tank dodges instead, it wins 29 of 32 as tank 0 and 31 of 32
  as tank 1, at 22.4 and 21.9 s. When both dodge, tank 1 wins 22 of 32, at
  28.0 s.
- Plotting against Learning: Plotting wins all 32 at 23.2 s. When Plotting
  dodges, it still wins all 32, at 24.4 s, and takes a median 27 damage in a
  duel instead of 44. When Learning dodges, it wins 4 of 32, at 30.8 s. When
  both dodge, Plotting wins all 32 at 31.3 s.
- Learning + move against itself: tank 0 wins 24 of 32 at 32.3 s. When both
  dodge, tank 0 wins 15 of 32 at 42.0 s.
- A Plotting shell that the tank does not dodge does a median 28 to 34 damage.
  One that it dodges does a median 6 to 7: the shell flies for about 2 s, too
  short to drive the 5 units or more out of its reach. Learning's shells, less
  often on target, do a median of 0 to 4 once dodged.
- The dodging tanks waited for 1,019 shells. They let 35 fly (3%), which would
  burst out of reach, and found no room or no support for 220 (22%). From the
  other 764 they drove a median 2.7 units. In 534 of those the shell landed
  while the tank was still driving, in 89 the tank got out of reach first, and
  in 141 it stopped short at a drop or a step.
- Two earlier rules were dropped. Driving away from the shooter took the tank
  to where a shell aimed at its middle flies on to, and the shell struck the
  front of the hull. Driving toward the shooter without tracing the shell drove
  into 37% of Learning's short shells.

## Tank driving

The first pass for [#195](https://github.com/aortez/space-wars/issues/195) includes
manual and CPU driving. The drive command ramps toward 2.5 m/s at 5 m/s².
Each wheel has its own suspension and torque-limited motor. Both motors
receive the same command. With one tire on dirt the other can grip a trunk
and climb it. The solver moves the chassis and transfers the opposite
reaction to loose ground and falling clumps. There are no pose corrections,
velocity overrides, added normal forces or automatic righting. Friction determines
whether the tank holds or slides.

Human and neural pilots can spin the wheels in either direction at any
angle, even in midair or on the roof. Spinning the wheels in the air can
rotate the hull a little. It takes contact to push the tank along.
Releasing the throttle ramps the command down. At neutral the parking
brake engages if either tire touches a solid surface, even on a steep
bank. With both tires in the air the wheels coast.

The scripted CPU takes a more cautious approach. It looks for a tire
bearing weight and checks both hull pitch and the grade between the
wheels. Within 40° it can drive either way and settle to fire. Beyond
40° it considers only a downhill retreat, and only if both angles stay
within 60° and agree on the direction. It also checks the route before
backing down. The driving lab reports this direction as `cpu_downhill`.
The `supported` flag describes ordinary footing for the CPU.

Pausing, switching tanks and toggling Demo clear drive input. A held axis
must return to neutral before driving a newly selected tank.

The CPU makes a local decision every half second: approach while farther than
its firing range, back away while closer, and try to clear a blocked barrel
otherwise. The range is 18–32 units unless a host sets
`ScorchedConfig::cpu_range`. A terrain
height profile checks the next four units while moving, including ground
changed by a crater. Nine downward probes are spaced half a unit apart.
Adjacent samples may rise or fall by one cell plus 0.08 units of tolerance;
longer spans across at least the wheelbase/contact footprint retain a 40°
slope limit. A short 45° interpolated face alone no longer rejects the route.
It refuses large steps, drops, missing ground, other tanks and the world edge,
brakes before its shot,
and waits for a supported, stable firing pose. Three unsuccessful progress
checks produce a three-second retry cooldown; an unstable firing pose also has
a bounded wait. This is local repositioning, with no route search around large
obstacles. A CPU may hold at a crater and keep firing rather than cross it.

In the playable client, a stopped CPU on a tilt of at least 20° also checks for
nearby flatter footing. It can make a short move along a safe route, brake when
both wheels have settled on a better patch, and hold that position for its next
shot. It reuses the course driver's speed control and bounded retries. Existing
spacing, aim, shot timing and native support rules still apply; a new crater
can stop the move immediately without replacing its destination or retry history.

Bank, Drop and Barrage keep their stationary fixtures. Hillside and Roof keep
their scripted Demo shots; turn Demo off to drive manually in those encounters.
The headless runner retains the stationary duel by default; add `--cpu-driving`
to exercise the retained range-only CPUs, and add `--cpu-footing` for the playable
footing behavior. Both modes report drive distance, powered ticks,
planning checks and final controller mode with `--diagnostics`.

### Sprung-wheel comparison

Scorched Earth, Clock and Spacewars all share `engine_rapier::tank::spec`
for the sprung chassis, wheels and motors. At world scale the hollow-armor
chassis weighs about 24.75 t and each hull-alloy wheel weighs about 4.14 t
(33.02 t total). The wheels span 3.7 m from edge to edge and the settled tank
stands about 1.5 m to the chassis top. Each wheel has its own spring and damper
on `engine_rapier::rover::RoverAssembly`. The native joint model provides
spring travel and torque-limited rotation ([Rapier joint documentation](https://rapier.rs/docs/user_guides/rust/joints/)).

Scorched Earth, Clock and Spacewars draw the sprung tank with
`engine_core::tank::Drawing`. The sloped ends and shaded lower plate follow
the hull. Each wheel follows its own spring and angle, and the turret
points along the barrel the simulation reports. The picture fits the
body in play, including the comparison lab's different wheel sizes.

These frames show the three games on seed 42. In Spacewars, the pilot
is driving forward with the turret pointing back.

| Scorched Earth | Clock | Spacewars |
| --- | --- | --- |
| ![Two tanks at different heights on the hills](screenshots/scorched-earth/shared-tank.png) | ![The same tanks fighting under the clock face](screenshots/clock/shared-tank.png) | ![The red tank driving forward with its turret aimed left](screenshots/spacewars/shared-tank.png) |

To check the move into shared code for [#766](https://github.com/aortez/space-wars/issues/766),
we ran `scorched_cpu_lab --seconds 60 --footing --replay` on seeds 7, 42
and 91 with both round and angular grains. All six reports matched the
originals byte for byte, including the driving traces and shot histories.

In Spacewars the shared tank kept support for three seconds of driving on
level ground and on both 0.35 rad slopes. On four turning, orbiting planets
(seeds 5, 6, 7 and 9), the braked tank moved 0.20 to 0.31 m relative to
the ground in ten seconds. Both wheels stayed grounded at the end of each
run. The shared brakes and springs kept their Scorched Earth settings.

The wheel radius is 0.65 world units, versus the old decorative wheel radius of
0.30. Suspension rests at 0.52 with ±0.25 travel (anchored at chassis centerline);
stiffness is 3,500, damping 300, and each wheel has a drive-torque limit of 300
and braking limit of 120. Motor velocity-error damping is 240 and brake damping
is 600; this lets the tank sustain useful drive under load and hold hills when
braked while retaining the 2.5-unit/s target and command acceleration ramp. The
visible hubs and spokes follow actual wheel position and rotation. The hull
can pitch while the wheels move independently over a step. Drive force comes
from tire contacts, so wheels can slip against loose dirt and transmit forces
back into it. With either tire touching a solid surface, releasing the
throttle applies the pilot's brake after the command ramps down.
[Tank driving](#tank-driving)
describes how drivers can use the wheels when they lose their footing.

This assembly simulates wheels and suspension. There is no flexible belt,
track tension, or individual link chain. A belt would add a continuous contact
footprint and different behavior over gaps; that remains a separate comparison
to consider. Both player and CPU use the shared sprung running gear without
changing the CPU's range/ground-check policy.

Every scenario and benchmark now uses the shared sprung-wheel tank (the rigid
hull mode and its `--suspension` / `--rigid` switches were retired in `#766`).
Use `--cpu-driving` to benchmark moving tanks, or omit it to compare stationary
firing:

```sh
cargo +1.89.0 run --locked --profile ci -p scenario-scorched-earth \
  --example scorched_benchmark -- --shape angular --seconds 30 --seed 42 \
  --cpu-driving --replay --diagnostics
```

The historical 2026-10-11 torque-90 [sprung-wheel results](data/tank-suspension-20261011.json)
below retain 36 desktop runs from before the rigid-hull retirement (when
`--suspension` selected wheels against a rigid default and the chassis weighed
28.8 t with 0.55 ± 0.22 suspension). Every run conserves material
and passes full replay. Rigid stationary/moving duel, Hillside, Roof and Barrage
hashes still match the prior driving build for both shapes. Across the affected
packages, 1,464 unit tests pass; the Scorched display lifecycle test also passes
on both renderers. New fixtures check independent suspension travel over a
0.5-unit step, braking/reversing, CPU stopped firing, airborne drive refusal,
assembly switching and crater replay with both shapes and Off/Weak/Strong.

For 30-second seed-42 sprung-wheel runs (`ci`, median of three), Round stationary
mean/P95 is 0.544/1.931 ms and moving is 0.225/0.706 ms. Angular stationary is
0.380/1.124 ms and moving is 0.278/0.868 ms. Moving tanks produce different shots
and substantially different debris populations; these numbers do not isolate
suspension overhead or establish a general speedup. The prototype adds four
wheel bodies and four suspension joints across the two tanks. Picade timings
for this revision remain pending.

### Ordinary hill climbing, 2026-10-11

A manual report on the seed-42 duel hills exposed a limitation the 20° driving
course did not cover. With torque 120 and motor damping 80, a held drive stalls
around X=-10 on the approximately 30° ascent. Native support stays valid, the
hull has no contacts, the rear wheel stops against a cell corner, and the front
wheel spins. The same failure occurs with firing disabled. This is a reproduced
approach on the same seeded hills, not an extraction of the reported live game.

The tank now uses torque 300 and motor damping 240. The original wheel geometry,
mass, suspension, target speed, braking torque and support rules remain the
controls for this comparison. Raising torque alone to 300 still failed some
live-fire runs; motor response under load matters too. Enlarging the wheels
without corresponding gearing reduced the available ground force and did not
solve the stall. The shared Rover Lab and Spacewars rover defaults are unaffected.

The manual hill comparisons (`docs/data/tank-duel-climb-20261011.json`, in git history) retain quiet and
live-fire runs, with continuous drive and with two-second releases at X=-10,
-6 and -2. All eight candidate runs reach X=8 alive and supported; all eight
old-setting controls fail to reach it within 40 seconds. Times below start when
drive is first held, after two seconds of initial settling, and include the
six seconds of intentional stops where applicable.

| Terrain / opponent | Continuous drive | Three hill starts |
| --- | ---: | ---: |
| Quiet, either dirt shape | 18.07 s | 24.82 s |
| Angular, live enemy fire | 19.07 s | 26.43 s |
| Round, live enemy fire | 20.12 s | 27.63 s |

These are separately initialized tuning comparisons, with identical seed and
input schedules; terrain and shot outcomes can diverge after motion changes.
They do not prove that arbitrary craters are traversable. The new regression
tests use normal manual input on ordinary hills, including braking and restarting
on three inclines, plus a climb during enemy fire. Existing course, airborne,
inverted, steep-grade, braking and material-conservation checks also remain.

The user accepted the revised behavior after trying the updated local build.
Torque 300 and motor damping 240 are the accepted hill-climbing baseline for
further gameplay review.

```sh
cargo +1.89.0 run --locked --profile ci -p scenario-scorched-earth \
  --example scorched_duel_lab -- --shape angular --seconds 40 --replay \
  --stop-at=-10 --stop-at=-6 --stop-at=-2 --capture-dir /tmp/tank-duel-hill
```

Add `--quiet` to park the opponent and suppress new shots. Add `--torque 120
--motor-damping 80` to reproduce the previous wheel settings. The lab records
wheel/hull contacts, per-second motion, brake intervals and the first stall's
native snapshot. Held drive uses the pilot’s throttle and motor limits. `scorched_driving_lab` and `scorched_benchmark` accept
`--wheel-torque 120 --wheel-damping 80` for retained comparisons;
`scorched_support_lab` deliberately retains damping 80 for its frozen cases.

### CPU firing footing, 2026-10-11

The next ordinary-match review keeps the accepted motors, suspension, range
policy, aim and shot schedule. When a stopped tank is tilted at least 20°, it
looks 2.5 units in either direction for a supported route to flatter terrain.
The existing nine-probe profile must pass, and the destination footprint must
predict at most 18° tilt with at least 8° improvement. The usual firing-range
band is retained when already in range.

The estimate only selects a destination. Completion requires actual supported
footing, both wheel contacts for sprung tanks, at least 8° improvement to at
most 18°, and low linear/angular speed. After travelling at least 0.75 units,
the controller can brake once on a better patch before its predicted destination.
An unsuccessful settling attempt resumes the existing goal after one second.
Success holds the position until the next shot, subject to support, firing and
close-opponent spacing decisions. An unsuitable destination or exhausted goal
is remembered until the tank moves four units away. Terrain edits cannot start
unlimited fresh attempts at the same location.

The goal controller now lives in the production driving module; the lab exports
remain available. Intentional firing stops and manual/CPU switches suspend
progress measurement while preserving the destination, best progress, cooldown
and used retries. Newly unsafe routes stop the command immediately. Native
contacts, motor limits and the acceleration ramp continue to determine motion.

`scorched_cpu_lab` records complete ordinary matches, including both controllers,
ground probes, support, shots, footing candidates and per-second motion. Its
fork mode finds an opportunity with the retained CPU, clones the native world
and both controllers, then enables footing for only the selected tank. The
opponent remains unchanged. No controller reset, body adjustment or motor/aim
change is used at the fork.

```sh
# Full ordinary matches with the playable controller, including replay.
cargo +1.89.0 run --locked --profile ci -p scenario-scorched-earth \
  --example scorched_cpu_lab -- --shape round --seed 314 --seconds 60 \
  --footing --replay --capture-dir /tmp/tank-cpu-match

# Continue exactly the same captured world with the old and new controller.
target/ci/examples/scorched_cpu_lab --shape round --seed 314 \
  --fork-player 2 --seconds 20 --replay --capture-dir /tmp/tank-cpu-round
target/ci/examples/scorched_cpu_lab --shape angular --seed 310 \
  --fork-player 2 --seconds 20 --replay --capture-dir /tmp/tank-cpu-angular

# Time normal updates separately from the detailed diagnostic traces.
target/ci/examples/scorched_benchmark --shape round --seed 314 --seconds 30 \
  --cpu-driving --cpu-footing --replay
```

The [review receipt](data/tank-cpu-footing-20261011.json) and
full traces (`docs/data/tank-cpu-footing-traces-20261011.json.gz`, in git history) retain the captures,
commands, source identities and validation. Two naturally occurring opportunities
complete a move and hold for a shot:

| Frozen case, tank 2 | Initial tilt | Candidate at checkpoint | Range-only control at checkpoint |
| --- | ---: | ---: | ---: |
| Round, seed 314, fork tick 645; checkpoint 780 | 31.3° | 13.5° | 24.5° |
| Angular, seed 310, fork tick 193; checkpoint 360 | 24.3° | 9.8° | 22.4° |

The Round tank moves about 1.5 units by that checkpoint; the Angular tank moves
about 0.7. Later enemy impacts can change the footing again. These are useful
local positioning changes, not evidence of improved survival or win rates.

The full-match review covers 12 retained controls and 18 enabled matches across
both shapes, rigid and sprung running gear, and Off/Weak/Strong destruction.
All replay and conserve material. The 12 controls retain their previous hashes.
Footing goals activate in six of the 18 enabled matches: six of seven goals
complete; one is blocked by changing ground before the match ends. The two
separate frozen comparisons also replay exactly. Most ordinary matches do not
need a footing goal, and this controller does not find routes across arbitrary
cratered terrain.

Validation passes 57 scenario tests, four client control/render tests, formatting
and strict scenario-only Clippy. New regressions cover actual settled arrival
and firing, a fresh crater stopping the move, and CPU toggles retaining goal
history. Existing course, climbing, unsupported-drive and retry tests remain.
All 26 existing benchmark hashes remain unchanged; ten additional footing-enabled
benchmark runs pass replay and conservation, including both gears and destruction
strengths. Their individual update P95s range from 0.635 to 1.954 ms on the desktop
(`ci` profile). These are different combat/debris workloads and single timing
samples, so they do not isolate controller overhead or predict Picade frame rate.

The user accepted this CPU footing behavior following the local preview. It is
the current combat-driving baseline alongside the accepted hill-climbing tuning.

### Integrated driving validation, 2026-10-11

The accepted work is consolidated on main `6742d9f`, including its shared CCD,
terrain-clipping and client updates. The clean rebase changed no accepted source
file. Implementation revision `ba2fe55` passes 1,546 affected unit tests across
the client, shared physics/terrain, Scorched Earth, Rover Lab and Spacewars,
plus the Scorched UI lifecycle test on both vector and raster renderers.
Formatting and strict scenario-only Clippy pass.

The integration receipt (`docs/data/tank-driving-integration-20261011.json`, in git history) records
all commands, binary identities and results. All 36 desktop benchmark cases
retain their accepted observation hashes. All 36 Picade runs pass replay and
material audits with exactly the same final hashes as the desktop. The two
frozen footing comparisons also produce identical full reports across x86_64
and AArch64; their native starting snapshots match the accepted captures.
[Frozen traces](data/tank-driving-integration-traces-20261011.json.gz) retain
both architectures' controller histories, shots and motion.

Picade measurements below are whole simulation-update mean/P95 milliseconds,
medians of three serial 30-second seed-42 samples per mode/shape. The runner is
Rust 1.89.0 release with fat LTO, one codegen unit and static CRT linkage on a
Raspberry Pi 4. Dirt shapes alternate across repetitions.

| Dirt | Stationary rigid | Driving rigid | Driving wheels | Wheels + footing |
| --- | ---: | ---: | ---: | ---: |
| Round | 1.774 / 4.875 | 1.431 / 3.733 | 1.464 / 3.580 | 1.479 / 3.612 |
| Angular | 1.994 / 4.966 | 1.274 / 3.303 | 1.494 / 3.893 | 1.528 / 3.954 |

Seed 42 does not activate a footing goal. Separate seed-314 Round and seed-310
Angular runs do, with P95s of 4.135 and 2.977 ms respectively. The Weak/Strong
destruction smoke runs reach 6.820–8.930 ms P95; the worst individual update
across the matrix is 29.585 ms. Hillside, Roof and Barrage also pass. Moving
tanks change impact locations and debris populations, so these workloads do
not isolate controller overhead. They measure simulation cost, not rendered FPS.

The existing kiosk match was paused during measurement and resumed afterward.
No competing benchmark was present. Temperature endpoints range from 67.192
to 74.010°C; firmware throttle flags and undervoltage alarms remain zero.
Physical cabinet feel remains a hands-on follow-up; the automated control
mapping and both-renderer lifecycle checks ran on the desktop.

### Driving course and blocked-case baseline, 2026-10-11

The five driving courses use the normal terrain geometry, contact solver,
motors and dirt lifecycle. A finish flag is 19 units ahead of the
starting chassis. The HUD shows signed progress, the last controller mode,
current support, the route-probe refusal and both spring lengths. Changing
running gear, dirt or physics restarts the same obstacle.

The headless comparison clones one settled state into four continuations:
current CPU, retained two-probe CPU, neutral drive, and held drive in the intended direction. Held
drive now uses the pilot’s throttle. Use `--reference-support` for the old
per-contact motor cutoff. Both retain acceleration, torque limits,
collisions, the other tank and ordinary firing rules. No controller history, cooldown, body, velocity, contact or joint is
reset at the fork. The other tank uses the retained ground check in every
continuation, isolating the candidate's change to the selected tank. The neutral continuation exposes motion from gravity and
combat. Overridden trials retain the stored CPU mode; their trace labels do
not represent fresh CPU decisions.

```sh
cargo +1.89.0 run --locked --profile ci -p scenario-scorched-earth \
  --example scorched_driving_lab -- --course slope --shape angular --replay \
  --capture-dir /tmp/tank-slope

# Reproduce the original blocked duel, preserving combat and controller history.
cargo +1.89.0 run --locked --profile ci -p scenario-scorched-earth \
  --example scorched_driving_lab -- --blocked --reference-prefix \
  --reference-support --wheel-torque 90 --wheel-damping 80 --seed 42 --shape angular --replay \
  --capture-dir /tmp/tank-blocked
```

Use `--course flat|step|slope|trench|rubble`, `--shape round`, or
`--strength weak|strong` (`--rigid` was retired with the rigid hull in `#766`). Courses settle for 120 ticks before
the fork. `--blocked` instead captures after 60 consecutive blocked-ground ticks
within a 30-second search, without resetting the controller. Add
`--reference-prefix` to reproduce the older controller's failure state; omit it
to look for a current failure. Each trial
runs 12 seconds by default; `--seconds` changes that duration. `--player 2` is
available for ordinary duels. The capture directory contains the native Rapier
snapshot, starting observation/controller state, and full report. Reproduction
uses the recorded source, arguments and capture tick; the native snapshot alone
does not contain all scenario state.

The original baseline's results and source/binary identities (`docs/data/tank-driving-course-20261011.json`, in git history)
and [per-second traces](data/tank-driving-course-traces-20261011.json.gz) retain
32 cases before the profile change: both gears and dirt shapes on five courses, four blocked duels, and
eight rubble strength controls. All three continuations and their initialization
prefixes repeat exactly and conserve material. These are behavior measurements,
with no performance claim.

Before the profile change, both dirt shapes gave this result over 12 seconds:

| Course | CPU, both gears | Held drive, wheels | Held drive, rigid tracks |
| --- | --- | --- | --- |
| Flat | Finishes | Finishes | Finishes |
| 0.5-unit step | Finishes, with brief refusals | Finishes | Finishes |
| Nominal 20° slope | Stops before climbing | Stalls partway up | Finishes |
| 2-wide, 2-deep trench | Stops before the trench | Tips over | Gets stuck |
| Redeposited rubble | Stops before the pile | Stalls on the pile | Finishes |

The slope uses the existing half-unit grid and contains local 45° faces; this
is not a measurement of the maximum smooth slope either vehicle can climb.
The rubble is released through the shared material transfer with no kick. In
these runs all grains redeposit during the settling prefix, including Weak and
Strong, so this course measures uneven returned dirt rather than sustained
loose-pile traction. The ordinary duel continuations do include fresh debris.

The captured seed-42 wheeled duel starts at tick 124. Its CPU rejects a 45°
terrain face. From exactly that state, held drive advances 11.90 units with Round
and 11.88 with Angular; unchanged CPU progress is 1.46 and -0.76 respectively.
Neutral progress is -0.15 and -0.76. The held tank remains supported and alive at
the end. These cases establish a missed driving opportunity, while the trench
case shows why simply relaxing every refusal would be a poor adjustment.
The wheels also stall physically on the slope with a live 2.5 drive command;
that limitation needs separate mechanical tuning. A failed held-drive run does
not establish that every possible maneuver would fail.

In that baseline, all 14 existing stationary/moving duels, Hillside, Roof and Barrage comparison
hashes remain unchanged across both shapes. The 35 scenario tests, four client
tests and the display lifecycle test on both renderers pass. Scenario-only
strict Clippy passes; the dependency-inclusive check stops at a pre-existing
`collapsible_else_if` lint in `engine-rapier/src/spaceling.rs:395`.

### CPU terrain-profile check, 2026-10-11

The production CPU now uses the height profile above. The retained two-probe
check is isolated in `driving_lab::reference` for reproduction; gameplay uses
the new check. Support contacts, drive/brake response, suspension settings,
range selection, firing readiness and retry cooldowns retain their behavior.

The profile comparison (`docs/data/tank-cpu-ground-20261011.json`, in git history) records 24 course
and frozen-duel cases, each with four continuations and complete replay;
[full traces](data/tank-cpu-ground-traces-20261011.json.gz) retain the samples.
Every starting observation and native snapshot matches the original course
receipt. Reference CPU, neutral and held-drive continuations also reproduce
their original final observations. In the candidate continuation only the
selected tank's ground check changes.

| Frozen seed-42 case | Reference CPU net progress | Candidate CPU net progress |
| --- | ---: | ---: |
| Round wheels | 1.46 | 11.91 |
| Angular wheels | -0.76 | 11.77 |
| Round rigid tracks | 0.15 | 15.54 |
| Angular rigid tracks | 0.16 | 15.54 |

These are signed horizontal world units over 12 seconds from the captured
state. Moving changes later impacts, so held drive and neutral remain controls.
The wheeled CPU crosses the small step without route-check pauses, finishing
in 8.47 seconds after the settled start instead of 10.67. Both gears still stop
before the trench, about half a unit earlier than the reference. The rigid CPU
now finishes the slope and returned-rubble courses. The wheels advance to their
remaining stall and reach the existing cooldown; this pass does not change
the motor support gate or add route search. The goal experiment below identifies
false support refusals during that climb.

The footprint slope check also rejects a sustained steep staircase even when
each individual increment fits the cell-step limit. Regression coverage includes
forward/reverse steps and drops, altered ground, stopping before the trench,
bounded retry at a physical stall, original frozen-state identities, successful
continuations, and stable stopping before firing.

All 38 scenario tests, four affected client tests, and the display lifecycle
test covering both renderers pass. Scenario-only strict Clippy and formatting
also pass. The existing benchmark runner covers 26 before/after cases: ten
stationary duel, Hillside, Roof and Barrage cases keep their observation hashes;
16 moving matches cover both shapes, both gears, three seeds and wheeled
Weak/Strong dirt. All pass full replay and material checks. These are behavioral
comparisons; the runs do not establish a performance change.

### Goal driving and physical comparisons, 2026-10-11

`scorched_driving_lab --goal` adds a fifth continuation: reach the course flag
and settle within 0.2 world units. It started as a headless experiment; the
updated controller is now also selectable in playable driving courses, as
described below. Ordinary combat retains its existing range policy.
The intended integration is for combat to choose a destination or acceptable
range, and for a travel controller to handle speed and measured progress.

The original experiment requests 2.5 units/second on flat ground and at most 1.5 on
uneven ground, then tapers speed near the destination. It compares that target
with chassis velocity along the sampled route and adjusts the ordinary drive
input. Native wheel motors retain their torque limits, acceleration ramp,
braking and contact requirements. It does not move bodies directly or learn
new parameters during a trial. Three seconds without improving the best
distance starts a three-second cooldown, with two retries per goal. Rocking,
rolling backward and terrain changes do not replenish the retry allowance.
Unsafe ground is a separate blocked outcome.

```sh
cargo +1.89.0 run --locked --profile ci -p scenario-scorched-earth \
  --example scorched_driving_lab -- \
  --course step --shape angular --seconds 30 --goal --replay

# Change only torque; wheel size, cruising speed and brakes stay fixed.
target/ci/examples/scorched_driving_lab \
  --course slope --shape angular --seconds 30 --goal --wheel-torque 135 --replay

# Change wheel geometry at constant wheel mass and cruising speed.
target/ci/examples/scorched_driving_lab \
  --course slope --shape angular --seconds 30 --goal --wheel-radius 0.8 --replay
```

`--cruise-speed` accepts 0.1–2.5. Wheel torque accepts 30–480, motor damping
1–2400 and radius 0.5–1.0; current defaults are 300, 240 and 0.65 respectively.
Larger wheels retain their mass by adjusting density; their inertia and lever
arms change with their geometry. Each report records the settings. CPU,
reference, neutral, held and goal trials share the same complete starting
state within each setting. Different radii require different physical starts.

The pre-repair results (`docs/data/tank-goal-driving-20261011.json`, in git history) and
full traces (`docs/data/tank-goal-driving-traces-20261011.json.gz`, in git history) cover 48 cases,
both dirt shapes and both running gears, using the original support gate and
torque-90 baseline. Goal driving arrives and stays stopped
on flat and step courses: the wheels take 8.87 and 10.52 seconds from the settled
start. The rigid tracks also reach the slope and returned-rubble goals. Both
gears refuse the trench. Speed tracking, reverse travel, stopping, bounded
attempts and complete controller/physics replay have regression coverage.

With the old support gate, the torque sweep (90, 110, 120, 135, 150, 180) does not clear the wheeled slope
or rubble course, including under continuously held input. Radius 0.8 and 0.95
at torque 90 stall sooner. That experiment did not change the defaults.
The contact trace explains an additional defect: on the slope, both wheels can
touch 45-degree cell faces with the chassis near 20 degrees. Both contacts fail
the old 40-degree support-normal cutoff, and the following tick commands
zero drive despite real ground contact. For example, the torque-135 goal trial
hits this at ticks 552–554. A terrain-profile route check alone cannot fix the
separate motor support gate. The follow-up below corrects that classification
while retaining airborne and steep-slope constraints.

All 42 scenario tests and four affected client tests pass, as do scenario-only
strict Clippy and formatting. All 24 prior diagnostic reports and all 26 existing
benchmark observation hashes remain unchanged with default settings. The new
matrix passes replay and material checks throughout; it makes no performance
claim.

### Wheel support and climbing torque, 2026-10-11

In this trial the wheel support gate measured grade across the two wheel centers
and limited chassis pitch to 40°. It required a live contact with a positive
world-up normal and a local-up component of at least 0.5. This admits the small
45° terrain faces under a tank pitched about 20°, without authorizing drive
from terrain rays, vertical walls, an inverted chassis or airborne wheels.
Rigid-track support and the shared terrain engine are unchanged.

Torque 90 still reaches a physical stall after correcting support. Torque 120
was adopted for this course comparison, before the ordinary-hill correction
above; wheel radius, mass, top speed, acceleration, suspension and brake torque
were unchanged. From the
same 120-tick settling prefix, both held input and the ordinary CPU pass these
courses with Round and Angular dirt:

| Course | Time to finish at torque 120 | Torque 90, repaired support |
| --- | ---: | --- |
| Flat | 8.10 s | Pass |
| Step | 8.42 s | Pass |
| Slope | 9.90 s | Stalls |
| Returned rubble | 9.53 s | Stalls |

The CPU still refuses the trench. These finish times measure simulated travel,
not processor performance. Rubble largely redeposits during the settling prefix,
so this remains a rough-ground test rather than sustained loose-grain traction.

The receipt (`docs/data/tank-wheel-support-20261011.json`, in git history) and
full traces (`docs/data/tank-wheel-support-traces-20261011.json.gz`, in git history) retain 20 course
comparisons and 12 frozen failure comparisons. The new `scorched_support_lab`
captures the first old-gate support refusal, then clones the entire native world
and the already-running goal controller into old/new support pairs with goal,
held and neutral input. Cooldowns, progress history and retry budgets are never
reset. Different torque settings have different physical starting states.

```sh
cargo +1.89.0 run --locked --profile ci -p scenario-scorched-earth \
  --example scorched_support_lab -- --course slope --shape angular \
  --wheel-torque 90 --seconds 30 --replay --capture-dir /tmp/tank-support

# Reproduce a pre-repair comparison, including its old physical settings.
target/ci/examples/scorched_driving_lab --course slope --shape angular \
  --wheel-torque 90 --wheel-damping 80 --reference-support --reference-goal --goal --seconds 30 --replay
```

At the fork, all 12 frozen cases have live contacts accepted by the corrected
gate and rejected by the old one. That does not guarantee recovery: at torque 120 the slow captured
slope/rubble attempts still stall, even under held input. At torque 135 the
captured rubble goal recovers with both shapes, while the captured slope does
not. The fresh goal experiment also still stalls on slope/rubble at torque 120:
its 1.5-unit/s rough-ground target has different climbing behavior from a normal
2.5-unit/s approach. Those retained failures are the controls for the following
goal-controller change.

Validation passes 46 scenario tests, four affected client tests, strict
scenario-only Clippy and formatting. Tests cover the actual corner failure,
ordinary CPU and held-input crossings, stable slope braking, live-contact 50°
drive refusal in both directions, inversion, airborne driving, trench refusal,
material conservation and replay. Six explicit old-support comparisons match
their previously captured native starts and all five final observation hashes.
All 26 existing benchmark cases pass material/replay checks; the 14 rigid and
scripted cases retain their hashes, while the 12 wheel cases reflect the changed
support/tuning. The display lifecycle test passes on both renderers. Incidental
timings do not establish a performance change.

### Goal climbing and bounded retreat, 2026-10-11

The goal controller now keeps its requested cruising speed on a climb: either
the forward terrain profile rises more than 0.08 per unit, or the chassis is
still pitched uphill by more than 5°. Keeping speed until the chassis clears
the crest avoids slowing while the rear wheel is still climbing. Other uneven
ground retains the 1.5-unit/s target, and the approach to the destination still
tapers speed. These goal-policy comparisons held the earlier torque-120,
damping-80 settings, wheel size, suspension, brakes and native support gates
fixed.

After three seconds of failed progress, a retry consumes one of the same two
allowances and waits the same three-second cooldown. If the route behind is
safe, it backs up at up to 1.5 units/s for a four-unit run-up, then brakes before
trying forward again. The target is measured from the actual post-cooldown
position, accounting for any rollback. Rear terrain is checked every tick;
new holes or hazards stop the retreat, and a six-second deadline bounds an
unsuccessful maneuver. Overall best distance and used retries are retained.
After a completed retreat, progress within the new attempt is also measured
monotonically, allowing time to cover the deliberate run-up. Rocking and terrain
edits cannot replenish the allowance. Arrival requires live support.

The [receipt](data/tank-goal-climb-20261011.json) and
full traces (`docs/data/tank-goal-climb-traces-20261011.json.gz`, in git history) cover 20 fresh course
comparisons and eight frozen failures, all with replay and material checks.
Both shapes and both running gears reach and stop at flat, step, slope and
returned-rubble goals; both refuse the trench. With wheels, arrival from the
settled start takes 8.87, 9.23, 10.72 and 11.38 simulated seconds respectively.

The four original support-refusal captures retain their native starting world
and already-running controller. On the corrected support, the old goal policy
still stalls; the revised policy arrives after one retreat, using one retry.
The four mechanical-stall captures use corrected support throughout and retain
the old controller's already-consumed retry and pending cooldown. The revised
policy arrives after that cooldown without needing another retreat. These are
different interventions from resetting the controller at the fork.

```sh
cargo +1.89.0 run --locked --profile ci -p scenario-scorched-earth \
  --example scorched_support_lab -- --shape angular --course slope \
  --wheel-torque 120 --compare-goal --seconds 45 --replay

# Fork at the original goal's mechanical-stall cooldown on corrected support.
target/ci/examples/scorched_support_lab --shape round --course rubble \
  --wheel-torque 120 --compare-goal --stalled-prefix --seconds 45 --replay

# Retain the old goal policy in an otherwise current course comparison.
target/ci/examples/scorched_driving_lab --course slope --goal \
  --reference-goal --seconds 45 --replay
```

The playable client defaults to Goal driver in the courses. V enables it; R
restarts the obstacle. The existing driver button provides stationary and
range-policy comparisons. At this stage integration was course-only: ordinary
combat still chose its drive input with the range controller. All 26 existing
benchmark hashes remain unchanged. Four old support comparisons also reproduce
their native starts, goal histories and all six final continuation hashes.

Validation passes 52 scenario tests, four affected client tests, strict
scenario-only Clippy and formatting. Coverage includes both shapes, native
replay, stopping, recovering the retained stalls, a newly blasted hole behind
the tank, retreat timeout, airborne arrival refusal, exhausted retries and
history across manual/driver switches. The display lifecycle test covers both
renderers. These finite courses establish a useful next prototype, not general
path planning or reliable travel across arbitrary destruction.

### Rigid-track first-pass validation, 2026-10-11

[The retained results](data/tank-driving-20261011.json) identify the main baseline
(`ca9b229`), candidate source files, binaries and all 34 desktop runs. All runs
conserve material and pass complete replay. Stationary duel, Hillside, Roof and
Barrage observation hashes match main exactly for both dirt shapes. Weak/Strong
moving duels also pass. There are 1,455 passing affected unit tests and one
display lifecycle test covering both renderers. Fixtures include level travel,
reversing, braking, a 25° climb, 50° propulsion refusal, crater debris, CPU
stop/fire, cliff refusal and bounded retries against an obstruction.

These are median whole-update timings from three serial 30-second seed-42 runs
per row, Rust 1.89.0 `ci` profile, on the desktop:

| Dirt | CPU | Mean ms | P95 ms |
| --- | --- | ---: | ---: |
| Round | Stationary | 0.305 | 1.054 |
| Round | Driving | 0.428 | 1.388 |
| Angular | Stationary | 0.356 | 1.124 |
| Angular | Driving | 0.369 | 1.245 |

Moving tanks alter impact locations and debris workloads, so this is not an
isolated controller-cost measurement. Round stationary timing is essentially
unchanged from main. Angular measurements varied substantially: baseline means
ranged 0.353–0.517 ms and candidate means 0.351–0.526 ms; no speedup is claimed.
Both CPUs actually move and fire on the normal seed-42 map. The local controller
eventually holds at blocked ground, which remains a useful hands-on tuning case.

The aarch64 build passed four replay/audit runs on the Picade. Its timings are
excluded because another independently owned benchmark was active. Our timing
run was stopped without changing that workload. An isolated Picade timing pass
and physical cabinet control review remain pending; these desktop results are
not a rendered FPS claim.

## Roof comparison

Choose **Roof** in the upper button row, or cycle with **J / left shoulder**
after Hillside. A tank waits on a bridge above a cave. Demo fires one ordinary
shell from below after two seconds. **Physics / K / right face** cycles weak,
strong and off on the same roof and shot; **Dirt / T / top face** switches
Angular and Round. **Reset / R** replays. Turn Demo off to aim and fire manually.

The initial weak roof holds its own weight. After the shot thins it, the shared
beam rule cracks one column, then the long remaining ledge falls. The upper
tank falls with it; the chunk can chip on impact and dirt can return to terrain.
Strong material holds the damaged roof. Off keeps blast deformation without
strength-driven cracks. The status line separates roof cracks, ledge breaks,
and clump breaks. Details and headless commands: [roof comparisons](roof-collapse.md).

## Bank-collapse comparison

**Collapse** (K / right face) enables the shared bank-yield prototype and resets
on the same seed. It starts **off**. **Barrage** (J / left shoulder) resets into
60 seconds of falling shells, one every two seconds, followed by unlimited rest.
It keeps firing after tank deaths. The same scene button next opens **Bank test**,
then **Low drop**, **High drop**, **Hillside**, **Roof**, and **Duel**; **Demo** returns isolated tests to the duel and switches hillside/roof between demo/manual. Switching dirt or collapse restarts the current comparison.
The header shows the choices; the status line shows time and released bank cells.

For a packing comparison, choose **Angular**, leave **Collapse off**, then **Barrage**.
Watch the ground during the quiet tail and repeat with Round dirt. Enable collapse
separately to compare crater-rim shedding. These changes alter later impacts and
pile shapes, so equal seeds do not imply identical contact workloads.

The shared layer peels exposed tops with a steep adjacent drop in the direction
of gravity. It watches a two-cell neighborhood of material release/deposition,
waits 0.35 seconds, and can release up to four cells from one field per 0.1 seconds.
It checks at most 64 queued candidates per scan and tracks at most 4,096.
Automatic shedding pauses if it would take the total loose population above 48;
impacts retain access to the normal 192-grain pool. Refusals retain the dirt and
retry later. Removed cells inherit the source's velocity and spin without a kick.

The 50° repose setting is a grid-sampled threshold, not a measured soil angle.
This surface-shedding prototype applies equally to eligible materials. The separate
optional bank-strength experiment below handles short undercut ledges. It leaves undisturbed terrain alone. Blocked deposits
can still leave piles permanently loose. Collapse
is optional because it can increase obstruction, saturation and update cost.

The same `LooseTerrain::slump` call is wired into Spacewars' existing edit boundary,
using its point/spherical gravity solver and body poses. Released grains and
fragments join the ordinary actor/query registries; base/flag support is reconciled
with the new geometry. Spacewars enables it through `LooseTerrainConfig::slumping`
and the headless runner's `--slumping` switch. The launcher now offers combined
Weak/Strong presets while plain grains retain their existing behavior. Terrain Lab
retains the default with collapse off.

```sh
cargo run --locked --release -p scenario-scorched-earth --example scorched_benchmark -- \
  --shape round --seconds 120 --bombardment-seconds 60 --slumping --replay --diagnostics
cargo run --locked --release -p scenario-spacewars --example loose_terrain_benchmark -- \
  --mode angular --scene combat --seconds 60 --slumping --diagnostics
```

Omit `--slumping` to compare the existing behavior. The bombardment runner reports
active and tail timings separately, with per-second samples on stderr. The tail
begins when launches stop; an already airborne shell can still land in it.
Slumping diagnostics include pending checks, releases, tracking overflow and
cumulative capacity/fragment refusals; rejection counts are attempts, not lost cells.
All auditing, hashing and replay remain outside the timed update.

## Hillside encounter and shared physics presets

The **Hillside** button opens a filled, uneven hillside with the current dirt shape
(initially Angular) and Weak physics. **J / left shoulder** also reaches it after the high-drop test.
The right tank aims into the slope below the left tank. Demo fires ordinary
shells at 2, 10 and 18 seconds, followed by a quiet tail. There is no initial
tunnel or supporting pier: successive circular craters excavate the undercut.
With Weak physics, a sufficiently undermined section can fail, fall and chip
on a hard landing. Nothing cuts terrain or spawns fragments on a timer.

**V / right shoulder / Demo** switches to manual play and resets the encounter.
The right tank remains selected and pre-aimed: use Fire, or change angle/power.
Demo recalculates its ballistic aim from the tank's current pose before each
shot; manual play retains the player's chosen angle and power.
**K / right face** cycles Weak → Strong → Off and restarts the same encounter.
**T / top face** changes Round/Angular grains; Reset repeats the current setup.
Weak enables bank failure, falling-clump chipping and deposition. Strong and
Off provide comparisons; Off still retains ordinary conserved blast debris.
The status line counts shots, bank breaks and clump breaks separately.

The hillside's crater and contact outcomes depend on the system math library as
well as the seed and shape. Seed 42 can leave a Weak bank holding or a falling
fragment below the chipping threshold. Its automated test requires shell impacts,
dirt release and deposition, material conservation and clone replay for both
shapes and all three strengths. The controlled Bank, Drop and Roof tests require
bank collapse, hard-impact fracture and loss of tank support respectively.

The upper **Physics** button (Tank + Collapse / Tab + K) applies the combined
preset to ordinary hills and barrage too. Their separate Collapse toggle still
controls surface shedding; a nonmatching combination is labelled Custom.
Isolated Bank and Drop tests keep their existing strength-only controls.
Spacewars exposes the same combined thresholds under **Settings → Dirt physics
(trial)**, with Round/Angular choices; see [shared settings](shared-loose-terrain.md).

The Scorched benchmark has `--hillside`. The companion Spacewars quarry uses
an ordinary cannon hit on a rotating material planet, with another ship on the
uneven ledge. Both use the production terrain lifecycle. `--require-lifecycle` makes a
run fail unless a weapon hit, bank failure, impact chipping and some deposition
all happen. It is intended for the Weak comparison, not the holding controls.
This gate evaluates the actual run; changing the system math library can change
whether the same seeded encounter completes the whole sequence.

```sh
cargo +1.89.0 run --locked --release -p scenario-scorched-earth --example scorched_benchmark -- \
  --hillside --cohesion weak --shape angular --seconds 30 --replay --diagnostics --require-lifecycle
cargo +1.89.0 run --locked --release -p scenario-spacewars --example destruction_benchmark -- \
  --strength weak --shape angular --seconds 30 --replay --diagnostics --require-lifecycle
cargo +1.89.0 run --locked --release -p scenario-spacewars --example destruction_benchmark -- \
  --curved --strength weak --shape angular --seconds 30 --replay --diagnostics --require-undercut
cargo +1.89.0 run --locked --release -p scenario-spacewars --example loose_terrain_benchmark -- \
  --destruction weak --seconds 30 --diagnostics
```

Use `--shape round` for the other contact shape, `--cohesion strong|off` for
Scorched and `--strength strong|off` for the quarry (omit the lifecycle requirement).
The Spacewars quarry is a development fixture; ordinary launcher worlds keep
their existing terrain generation. Counts and replay checks run outside timing.
The curved fixture starts with filled terrain and fires at 0, 8 and 16 seconds.
Its short crater roofs are inspected but can hold under low radial gravity;
`--require-undercut` requires actual irregular-overhang inspection, rather than
requiring every crater to collapse. Both fixtures retain the normal grain cap.
The updated hillside and quarry workloads are version 2; their geometry differs
from the October 6 measurements below.

![Filled hillside before firing](screenshots/dirt-overhang/local-angular-start.png)

[Undercut after two shots](screenshots/dirt-overhang/local-angular-undercut.png) ·
[Angular collapse after the third shot](screenshots/dirt-overhang/local-angular-collapsed.png) ·
[Round collapse](screenshots/dirt-overhang/local-round-collapsed.png) ·
[Strong bank holding after three shots](screenshots/dirt-overhang/local-round-strong.png).

### Irregular overhang review — 2026-10-08

The shared query follows stepped and tapered undersides and uses the full
sampled gravity vector when calculating the root moment. Its limits remain
16 columns and eight cells per column, with a complete perimeter check and
conservative retention of additional supports and unknown geometry. See
[the shared model and its limits](shared-loose-terrain.md#local-bank-strength).

Seed 42 with Weak physics breaks one irregular bank in both games and both
grain shapes. The hillside releases 32 bank cells, then chips another 8 / 12
cells (Round / Angular). The quarry releases 51 bank cells and chips 11 / 14.
At 30 seconds, cumulative deposition from all releases is 59 / 103 cells in
the hillside and 3 / 3 in the quarry. Strong and Off retain their banks.
The curved-planet case creates and inspects irregular crater roofs, which
hold under the sampled load. Its three ordinary cannon hits also exercise
material-capacity refusal. All material remains accounted for.

Picade whole-scenario step timing, mean / p95 / maximum in milliseconds:

| Weak physics, 30 seconds | Round | Angular |
| --- | --- | --- |
| Filled hillside | 1.16 / 2.55 / 20.44 | 1.26 / 2.50 / 20.78 |
| Uneven rotating quarry | 3.84 / 4.79 / 47.65 | 4.31 / 5.26 / 48.93 |
| Curved planet, three shots | 6.37 / 9.70 / 17.64 | 7.87 / 10.81 / 23.17 |

These are one sample per configuration, with rendering, audits and replay
outside the timer. The shapes produce different contact workloads. Fracture
spikes still exceed a 16.7 ms frame budget, especially in the quarry. The
filled hillside/quarry are workload v2, so their earlier v1 measurements below
describe different geometry.

The unchanged 120-second barrage reproduces its prior hashes; mean step cost
is 4.120 → 4.142 ms for Round and 2.165 → 2.186 ms for Angular. The existing
Spacewars combat/match benchmarks, both plain/slumping and combined Weak,
also retain every prior state hash. Their mean timings remain close; for
combined Weak match, Round is 7.809 → 8.027 ms and Angular 8.045 → 8.185 ms.
The kiosk was paused during headless timing.

The subsequent [compound CCD optimization](compound-ccd-pruning.md) reduces
the quarry impact spike while preserving these workloads and their physical
results. It applies through the shared physics world in both games.

Validation covers 822 engine/scenario tests, 60 benchmark executions representing
100 scene results, 48 replayed scenarios, 28 preserved baseline scene hashes,
and 50 matching desktop/Pi scene hashes (plus quarry/curved physical-motion
hashes). Hillside seeds 7 and 91 add repeatability/conservation checks; changing
the hill or grain shape can leave a bank holding after the same three shots.
Strict core/Scorched Clippy passes; Spacewars retains the same 17 existing warnings.

Raw measurements, source/binary hashes and validation (`docs/data/dirt-overhang-20261008.json`, in git history) ·
[per-second traces](data/dirt-overhang-traces-20261008.jsonl.gz) ·
[local runtime commands and status](data/dirt-overhang-local-live-20261008.txt).

### Gameplay comparison on the Picade — 2026-10-06

Historical results and screenshots for the earlier rectangular ledges:

30-second runs, shared Weak preset, seed 42. Whole-scenario simulation step,
mean / p95; rendering, audits and replay excluded:

| Encounter | Round | Angular |
| --- | --- | --- |
| Hillside | 2.10 / 3.79 ms | 1.39 / 3.32 ms |
| Rotating-planet quarry | 3.59 / 4.86 ms | 3.87 / 4.97 ms |

Both shapes broke one bank in each encounter. The hillside chipped 10 Round or
9 Angular cells; the quarry chipped 11 Round or 10 Angular cells. By 30 seconds,
the hillside had returned 27 / 20 cells and the quarry 4 / 1 cells (Round / Angular).
These are cumulative returns from all releases, not only the chipped patches.
Some piles remain loose. Strong and Off held their banks in all four comparisons.

Angular was faster in this hillside; Round was slightly faster in the quarry.
The shapes produce different evolving contact workloads, and each configuration
has one timing sample. These measurements do not establish a universal winner.
The kiosk was paused for headless timing. A mid-run device sample read 70.1°C
and 1.5 GHz; throttle status was unavailable.

[Raw runs and validation](data/dirt-gameplay-20261006.json),
[per-second traces](data/dirt-gameplay-traces-20261006.jsonl.gz).

The installed kiosk was also exercised through its ordinary menus and controller
input: Spacewars Weak/Angular, combat Weak/Round, hillside demo in both shapes,
a manual shot, and Strong holding the ledge. Live hillside samples were roughly
25–31 submitted FPS and 60 UPS at raster scale 2; these are separate from the
headless simulation timings above. Live command log (`docs/data/dirt-gameplay-picade-live-20261006.txt`, in git history).
The prior Spacewars dirt selection was restored. The device is left paused in
Weak/Angular hillside before the first demo shot; Resume starts the encounter.


## Clump-drop comparison

**J / left shoulder** cycles duel → barrage → bank → low drop → high drop → hillside → duel.
The on-screen **Drop test** button also cycles low/high/off. Each drop uses the
same 32-cell clump above a flat floor, holds it for two seconds, then releases it
with zero starting velocity. Low is a 0.3-unit gap; high is a 12-unit gap.

In a bank or drop test, **K / right face** cycles weak/strong/off strength and
restarts; **T / top face** switches Angular/Round dirt and restarts. The on-screen
**Reset** repeats the same choices. Compare **high + weak** with **high + strong**,
then use the low drop to check a gentle landing. Weak high drops chip locally;
low drops and strong high drops retain the clump. The status line reports chipped
cells. Entering Bank test also enables impact breakup of the fallen ledge.

Both scenarios use the [shared contact lifecycle](shared-loose-terrain.md#clump-breakup-on-impact).
Incoming speed and solver impulse must both qualify. No artificial kick is added
when a patch becomes grains. Strong/weak are prototype uniform thresholds;
chipping does not guarantee that all resulting loose material will redeposit.

```sh
cargo +1.89.0 run --locked --release -p scenario-scorched-earth --example scorched_benchmark -- \
  --shape angular --seconds 15 --drop high --cohesion weak --breakup --replay --diagnostics
cargo +1.89.0 run --locked --release -p scenario-scorched-earth --example scorched_benchmark -- \
  --shape angular --seconds 15 --undercut --cohesion weak --breakup --replay --diagnostics
cargo +1.89.0 run --locked --release -p scenario-spacewars --example loose_terrain_benchmark -- \
  --seconds 30 --slumping --cohesion 500 --impact-yield-speed 6 --diagnostics
```

Use `--drop low`, `--cohesion strong`, or `--shape round` for the corresponding
comparison. `--breakup` is separate from `--cohesion` in the runner so the earlier
bank experiment remains reproducible in isolation. Spacewars launcher defaults
are unchanged; its adapter and headless workload accept the shared opt-in.

### Impact comparison measurements — 2026-10-06

[Run data and executable/source hashes](data/dirt-impact-20261006.json) and
[per-second traces](data/dirt-impact-traces-20261006.jsonl.gz) retain 38 executions
and 68 scene results across desktop and Picade. All 34 corresponding scene hashes
match across hosts; the 16 before/after checks of existing scenes retain their
hashes with impact breakup disabled. All 28 Scorched replays pass. Tests pass for
812 core/scenario cases and three client input/render cases. Strict Clippy passes
for engine-rapier and Scorched; the broader Spacewars check reports 17 pre-existing
warnings in code unchanged by this pass. Its full test suite passes.

These Picade fixtures simulate 15 seconds, including the two-second hold. Numbers
are whole simulation-step mean/P95 milliseconds, excluding rendering, diagnostics,
conservation auditing and replay. Each configuration has one timing sample.

| Fixture, breakup enabled | Round mean / P95 | Angular mean / P95 |
| --- | ---: | ---: |
| Low drop, weak | 0.142 / 0.435 | 0.145 / 0.403 |
| High drop, weak | 0.498 / 1.046 | 0.315 / 0.879 |
| High drop, strong | 0.121 / 0.366 | 0.117 / 0.322 |
| Undercut bank, weak | 1.018 / 2.717 | 1.258 / 3.117 |

The high weak drop chips 12 cells once, while low and strong drops chip none.
Angular returns all 12 chipped cells by the end; Round returns two and retains ten
loose. In the bank test both roots fail once; the fallen clump then chips six cells
with Round or seven with Angular. The remaining loose totals are one and 34,
respectively. This is not a general packing improvement: the existing deposition
constraints still decide where individual grains can return.

The existing 120-second barrage (60 seconds firing, 60 resting, slumping on)
measures 4.292/15.036 ms for Round and 2.277/6.536 ms for Angular with breakup off.
With weak bank strength and breakup enabled it measures 4.322/15.256 and
2.278/6.582 ms. The existing 30-second Spacewars match averages 8.325 ms Round and
8.390 ms Angular with both strength rules off, versus 8.424 and 8.545 ms with both
on. These scenes produce **zero impact fractures** at the weak threshold; they
measure checking overhead, not the cost of repeated fragmentation. Small timing
differences are noise, not a speedup claim. The bank/drop fixtures and a rotating
planet integration test cover actual fracture and ordinary registry updates.

The kiosk stayed paused during headless timing; desktop timing finished before
the Yocto build started. A mid-run Picade probe measured 80.8°C and 1.5 GHz;
`vcgencmd` was unavailable, so this does not establish absence of throttling.
No timed case overflowed contact scanning or skipped a second fracture candidate.

### Impact comparison on the Picade

The final client is deployed to `sw-picade.local`, with the high drop paused
1.4 seconds before release, weak strength and Angular dirt selected. Resume to
watch it, use **right face** to compare strength, **top face** to compare shape,
and **left shoulder** to cycle fixtures. The [live record](data/dirt-impact-picade-live-20261006.txt)
covers both drop heights, both strengths and both shapes, bank breakup, and an
ordinary Spacewars launch/render smoke check with existing launcher settings.

![Weak Angular clump chips on landing](screenshots/dirt-impact/picade-drop-high-weak-angular.png)
![The same high drop with strong dirt stays intact](screenshots/dirt-impact/picade-drop-high-strong-angular.png)

Live drop scenes submitted roughly 30–32 FPS at about 60 simulation updates/sec;
the broken bank submitted 25.5 FPS at 59.8 updates/sec with the existing 2× raster
scale. These short live samples include rendering; headless timing above does
not. The client SHA-256 is
`b3bd23221d4cbbc3d6586a1711031910213159866f562f408327efe54e9b6ecb`;
the installed CLI is
`970fb7c88423601fef4889226ba5d8f88fc258054b2e855c1375424ccee5fae5`.
The service is active with zero restarts. After timing, only drop-view labels
changed to show clump breaks/refusals and the Bank test button; the exact
presentation-only patch and final source hashes are retained in the run data.

## Undercut banks and strength

Choose **Bank test** (click **Hills**, hold Tab+T / left+top face, or press
J / left shoulder twice from the duel). The orange outline marks a support that
is cut after two seconds. The same 33 cells are released and ejected at every
strength; the retained bank receives no blast impulse. This fixture uses one-unit
cells so the ledge is visible at the normal camera scale.

**Strength** cycles **weak → strong → off** and resets the same fixture. In this
scene K / right face does the same thing; T / top face still changes Round/Angular
dirt. Weak strength releases four root cells as grains and the remaining 44 ledge
cells as one falling chunk. Strong strength holds the same 48-cell ledge. Off
keeps the ordinary connectivity-only behavior. The on-screen **Reset** replays
the current comparison; the host's Pause → Restart returns to launch defaults.

Strength is also available on the normal hills and barrage through the upper
button or Tab+K / left+right face. Surface **Collapse** and bank **Strength** are
independent experiments. Bank test initially disables surface shedding to isolate
cohesion. Normal launch defaults remain strength off and collapse off.

This is a bounded cantilever model, not a full soil stress solver: one-sided,
fully observed ledges up to 16 cells long and eight cells thick are considered.
Unknown geometry, arches supported at both ends, and dynamic fragments are
retained. Strength is uniform and separate from blast hardness. Actor weight,
centrifugal loading, fatigue, and solid-fragment merging are not modeled here.
The falling chunk remains an ordinary collidable terrain body; loose samples use
the existing settling/deposition path.

```sh
cargo run --locked --release -p scenario-scorched-earth --example scorched_benchmark -- \
  --undercut --cohesion weak --shape angular --seconds 15 --replay --diagnostics
# Repeat with --cohesion strong or off, and --shape round.
```

The [2026-10-06 results](data/dirt-cohesion-20261006.json) contain 30 benchmark
executions (60 scene results), with all 30 desktop/Picade pairs matching hashes.
All 20 Scorched replays and 807 core/scenario/client tests pass. With cohesion off,
all eight existing scene hashes per host match the pre-change binaries.

Picade whole-update timings below exclude rendering. Bank runs last 15 seconds;
barrage runs last 120 seconds (60 firing, 60 resting), with surface collapse on.
These are single samples, so small timing differences are measurement noise.

| Picade case | Round mean / P95 | Angular mean / P95 |
| --- | ---: | ---: |
| Weak bank, ledge falls | 0.882 / 2.437 ms | 1.028 / 2.509 ms |
| Strong bank, ledge holds | 0.530 / 1.684 ms | 0.544 / 1.760 ms |
| Existing barrage, strength off | 4.286 / 15.005 ms | 2.250 / 6.522 ms |
| Same barrage, weak strength | 4.302 / 15.270 ms | 2.269 / 6.682 ms |

The standard barrage and Spacewars runs did not produce eligible cantilever
failures at strength 500; they measure checking overhead. Spacewars match means
were 8.281 / 8.309 ms (Round / Angular) with strength off, versus 8.283 / 8.276 ms
with it enabled. The bank fixture exercises actual fracture. Its weak Angular
case still has 32 loose cells after 15 seconds, versus one for Round; the fallen
chunk stays solid, and existing packing limits can keep material loose. This
pass does not force deposits or merge solid fragments into the fixed field.

Per-second [diagnostic traces](data/dirt-cohesion-traces-20261006.jsonl.gz) include
cohesion load/resistance, failures, held checks, capacity denials and pending work.

The deployed Picade comparison is captured with [weak Angular strength](screenshots/dirt-cohesion/picade-bank-weak-angular.png),
[strong Angular strength](screenshots/dirt-cohesion/picade-bank-strong-angular.png),
and [weak Round strength](screenshots/dirt-cohesion/picade-bank-weak-round.png).
[Live checks](data/dirt-cohesion-picade-live-20261006.txt) showed 60 UPS and roughly
27–29 FPS at raster scale 2; these display timings include the existing render
cost and are separate from the headless table. The kiosk is left paused in a
fresh weak/Angular bank test, before its cut. Resume to watch it.

## Saturated craters and capacity — 2026-10-06

Scorched Earth and Spacewars now apply each blast's impulse to existing loose
dirt and solid fragments even when the new crater will not fit. Admission still
retains the entire refused material transfer: no partial crater, lost material,
new IDs or forced deposits. Accepted releases receive the impulse once as before.
Scorched tank damage and Spacewars mining keep their independent behavior.
The shared `LooseTerrain::commit` failure contract itself is unchanged; the
scenario applies the impulse separately at the existing lifecycle boundary.

`saturated_crater` fixtures fill the pool exactly, then repeat with one free
slot. They cover both shapes, nearby and distant grains, multiple impacts on
rotating Spacewars surfaces, material/ID conservation and clone continuation.
Both fixtures fail on the previous implementation and pass with the fix.
An additional Scorched case checks that accepted grains receive one impulse.
All 794 tests across the shared terrain/physics crates and three scenarios pass.
Strict Clippy for the shared crates and Scorched, format/diff checks, and native
and static AArch64 release builds also pass.

Both runners now report current `available_slots` and the most recent
`last_capacity_rejection: { requested, available }`, alongside settling reasons.
The refusal snapshot is historical: it need not equal current headroom.
For example, the Round/collapse-on seed-42 barrage first requests 39 grains
with 38 slots free, and later requests 33 with zero free. At 192 its final
18 loose grains are obstructed; at 256 its final 18 fail the collapse repose
rule. These are retained material, not missing cells.

**Keep the default at 192.** A 256-grain pool reduces refused releases in these
stress cases but does not eliminate them or solve blocked/repose-limited returns.
It increases Spacewars match cost and also costs more on the second seeded
Angular Scorched terrain. Capacity stays configurable for experiments; automatic
eviction or deposition through actors is not part of the policy.

Full measurements (`docs/data/dirt-capacity-20261006.json`, in git history) and
[per-second traces](data/dirt-capacity-traces-20261006.jsonl.gz) retain all
56 executions (26 desktop, 30 Picade), source/binary identities and audits.
All 40 Scorched runs pass a complete replay outside timing. Corresponding
desktop/Picade hashes agree across 48 configurations; repeated Picade
outcomes agree too. Loose-enabled runs conserve material and pass their audits.
No-refusal controls retain their previous hashes. The Round Scorched stress
case intentionally changes: disturbing the existing pile changes later contacts,
and at 192 refused blasts rise from three to six. This fix restores the physical
response; it does not promise fewer refusals at the same capacity.

Picade, seed 42, collapse on: Scorched runs 60 seconds of barrage plus 60 seconds
of rest; Spacewars runs 30 seconds of heavy asteroids every second. Each capacity
has three repetitions, with order alternated. Columns show **192 → 256**; mean
and P95 are medians of the run statistics, worst is the largest observed update.
Changing capacity changes later impacts and piles, so this is a whole-scenario
cost comparison rather than an equal-work microbenchmark. Combat and seed-42
Angular Scorched never use the extra slots; their small timing differences are
run variability. Profiling is off;
rendering, audits and replay are outside update timings.

| Scene | Shape | Mean (ms) | P95 (ms) | Worst (ms) | Refused blasts | Final loose |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Scorched | Round | 4.292 → 4.363 | 15.273 → 15.305 | 44.894 → 47.158 | 6 → 1 | 18 → 18 |
| Scorched | Angular | 2.274 → 2.331 | 6.542 → 6.821 | 30.122 → 34.739 | 0 → 0 | 50 → 50 |
| Combat | Round | 1.040 → 1.018 | 3.554 → 3.449 | 11.211 → 10.392 | 0 → 0 | 35 → 35 |
| Combat | Angular | 1.887 → 1.841 | 6.719 → 6.580 | 30.290 → 26.913 | 0 → 0 | 1 → 1 |
| Match | Round | 8.591 → 9.562 | 19.979 → 24.419 | 53.981 → 51.604 | 2 → 1 | 104 → 156 |
| Match | Angular | 8.583 → 9.465 | 20.314 → 25.048 | 46.577 → 58.596 | 2 → 0 | 53 → 90 |

The existing collapse-off and loose-disabled controls also ran, plus Scorched
seeds 4242 and 777 on desktop. At seed 4242, Angular's refusals drop from three
to zero with 256, while its update mean rises from 0.386 to 0.451 ms; seed 777
and the other unaffected shape/configurations receive no additional releases.
Some Picade updates exceed 16.7 ms at either capacity. The kiosk was paused
before/after every headless measurement; temperature endpoints were 73.0–81.8°C,
CPU0 frequency endpoints 1.5 GHz and undervoltage alarms zero. These endpoints
do not describe every intervening clock change.

Reproduce the fixtures and capacity comparison with:

```sh
cargo +1.89.0 test --locked --profile ci -p scenario-scorched-earth -p scenario-spacewars \
  --lib saturated_crater
cargo +1.89.0 run --locked --release -p scenario-scorched-earth --example scorched_benchmark -- \
  --shape round --limit 256 --seconds 120 --bombardment-seconds 60 --slumping --replay --diagnostics
cargo +1.89.0 run --locked --release -p scenario-spacewars --example loose_terrain_benchmark -- \
  --limit 256 --seconds 30 --slumping --diagnostics
```

Repeat with `--limit 192`; use `--shape angular` for Scorched's other grain shape.
The Spacewars command includes both shapes and loose-disabled controls in both
combat and match. Omit `--slumping` for the collapse-off comparison.

The Yocto client build is deployed and verified on `sw-picade.local`.
Live checks cover Spacewars combat with loose dirt/heavy asteroids and both
Scorched shapes. The live Round barrage completes all 30 impacts without a
refusal on the launcher's current terrain; the seeded on-device benchmark and
saturated-crater fixtures exercise refused releases.
[Installed hashes, service state and live captures](data/dirt-capacity-picade-live-20261006.txt)
record the check. Combat settings are restored and a fresh Round/collapse-on
barrage is paused for review. PR #174 remains unchanged.

## Packing spike reduction — 2026-10-06

Spacewars' block terrain now queries all possible candidate cuboids in one
scan of current colliders. It retains every blocker per cell, then excludes
exactly the grains being retired by each alternative plan. Dropped grains
block again; unknown collider identities always block. Evidence lasts only
for that immutable packing query, including bodies moved before a physics
step. Final surface clearance remains independent. Matching also sorts its
fixed cell priorities once per assignment and reuses visited-grain storage
instead of repeatedly allocating search sets. Placement order, movement limits,
repose, the eight-plan/64-grain budgets and the 192-grain pool are unchanged.

Two new Spacewars fixtures preserve the difficult 27- and 37-grain block-terrain
queries. Together with the five existing Scorched comparisons, all seven reports
remain byte-identical before/after on desktop and Picade: 560 repeated inspections
across 14 host/case pairs. The larger Spacewars query's median enclosing packing
time on Picade is 24.433 → 6.394 ms; this includes inspector work. Production workloads
below have profiling disabled. New tests compare batched clearance with live
individual queries for every excluded subset, including rotated/offset colliders,
collision groups, sensors, disabled shapes, unflushed movement and replacements.
Unknown blockers and invalid query geometry stay conservative.

Full record (`docs/data/dirt-packing-cost-20261006.json`, in git history),
[workload traces](data/dirt-packing-cost-traces-20261006.jsonl.gz), and
[stage summaries with worst ticks](data/dirt-packing-cost-profiles-20261006.jsonl.gz)
record the immediately preceding deployed runtime and this pass's source/binary
identities. There are 36 unprofiled benchmark executions: 20 desktop and 16 Picade.
All 48 paired scene outcomes match, including final hashes and material/work
counters; corresponding desktop/Picade hashes agree. All 24 Scorched runs pass
full replay and conservation, and loose-enabled Spacewars retains material.
The 261 relevant tests, strict Clippy, format/diff checks, native/static-AArch64
release builds and Yocto client build pass.

Picade, seed 42, collapse enabled, 30-second Spacewars workloads. Each build
has three repetitions with build order alternated. Mean and P99 columns are
medians of the three run statistics; worst is the largest update over all three.
These timings exclude rendering and are not a maximum-latency guarantee.

| Scene | Shape | Mean before → after (ms) | P99 before → after (ms) | Worst before → after (ms) |
| --- | --- | ---: | ---: | ---: |
| Combat | Round | 1.063 → 1.006 | 7.081 → 5.597 | 24.756 → 13.896 |
| Combat | Angular | 2.436 → 1.823 | 48.467 → 14.218 | 125.404 → 27.058 |
| Match | Round | 8.312 → 8.278 | 31.523 → 30.173 | 64.685 → 51.852 |
| Match | Angular | 8.331 → 8.269 | 29.626 → 28.587 | 55.539 → 46.520 |

A separate profiled comparison isolates the same Angular combat tick, 1,593:
block-cell clearance falls from 56.425 → 0.486 ms, and enclosing packing from 87.725 → 20.091 ms.
These inclusive diagnostic spans are not included in the unprofiled table and
must not be added together. The remaining spike includes assignment work and
the ordinary physics step.

The large gain is in block-terrain combat packing. Match means remain close;
this is not a claim that every scene is substantially faster. Scorched's two
shapes and collapse-off controls also ran as single pairs on Picade, while
desktop adds Scorched seeds 4242 and 777. Their physical outcomes are unchanged.

Scorched, seed 42, 60 seconds of barrage plus 60 seconds of rest; these single
pairs also show why an isolated worst tick is not evidence of a universal speedup:

| Shape | Collapse | Mean before → after (ms) | Worst before → after (ms) | Final loose, unchanged |
| --- | --- | ---: | ---: | ---: |
| Round | Off | 1.180 → 1.185 | 29.247 → 27.341 | 0 |
| Round | On | 3.679 → 3.517 | 52.775 → 44.306 | 21 |
| Angular | Off | 1.445 → 1.435 | 21.358 → 27.598 | 0 |
| Angular | On | 2.290 → 2.267 | 29.096 → 27.204 | 50 |

The kiosk was paused before/after every measurement. Temperature endpoints were
71.1–81.3°C and CPU0 frequency endpoints 1.1–1.5 GHz; undervoltage alarms were zero.
The first baseline began at 1.1 GHz, and endpoints cannot rule out intervening
frequency changes. All repetitions are retained, including that slower run.
Angular combat's three baseline maxima span 93–125 ms, versus 24–27 ms after.
Some updates still exceed 16.7 ms, and full-match physics/rendering remains
separate work. Capacity is unchanged: the Round Scorched stress case still
retains material from three refused releases at the 192-grain limit.

The verified client is deployed to `sw-picade.local`. Live checks exercised
Spacewars' combat duel with loose dirt and heavy asteroids, followed by both
Scorched grain shapes with collapse and barrage enabled. Combat settings were
restored; a fresh Round/collapse-on barrage is left paused for review.
[Deployment and live samples](data/dirt-packing-cost-picade-live-20261006.txt)
record the installed hashes, service state and screenshots. PR #174 is unchanged.

## Destruction cost — 2026-10-06

Opt-in [stage timings](shared-loose-terrain.md#optional-stage-timings) identify
repeated surface reconstruction as a large part of Round's bombardment spikes:
about 27% of active update time in the Picade trace, and 35–36 ms on several
of its worst ticks. Collider publication is comparatively small. Block terrain
in Spacewars has a different hot path: repeated candidate-cell clearance.

The shared preview now reconstructs each owner's polygons once per immutable
field, and retains the unchanged source's clipped tiles across alternatives in
one packing query. Block-cell clearance also reuses results for the exact same
retiring grain group; omitted grains still become obstacles. The caches end
with the query. Patch order, clipping arithmetic, placement order, clearance,
repose, the eight-plan/64-grain bounds, and the 192-grain pool are unchanged.

The existing four Scorched snapshots, the tank-omitted comparison, and two
fresh Spacewars block-terrain captures produce byte-identical inspection
reports before/after. Each is repeated ten times per build on desktop; the five
Scorched comparisons are repeated on Picade too. The new regression revisits
overlapping proposals, chunk seams and field edges to check that proposed
geometry never contaminates the immutable source cache. All 259 relevant
tests pass, including actor movement, repeated blasts, conservation and replay.
Strict Clippy passes for terrain, Rapier and Scorched with `--all-targets
--no-deps -- -D warnings`; format and diff checks pass.

Full record (`docs/data/dirt-performance-20261006.json`, in git history),
[per-second workload traces](data/dirt-performance-traces-20261006.jsonl.gz), and
per-second stage summaries with worst ticks (`docs/data/dirt-performance-profiles-20261006.jsonl.gz`, in git history)
retain source/executable identities, commands and telemetry. There are 40 final
runner executions: 20 desktop and 20 Picade. Timings below have profiling off.
Both Scorched shapes have three paired Picade repetitions, with build/shape
order alternated; the table reports median run statistics and the worst
individual update over all repetitions. Scorched runs 60 seconds of barrage
plus 60 seconds of rest. All measured before/after outcomes match exactly,
including every paired material/work counter, final state hash, and corresponding
desktop/Picade hash. This pass changes cost, not which dirt returns to terrain.

Picade, seed 42, collapse enabled; times in milliseconds per update:

| Shape | Whole-run mean before → after | Bombardment P95 before → after | Worst update before → after | Final loose, unchanged |
| --- | ---: | ---: | ---: | ---: |
| Round | 3.904 → 3.501 | 26.264 → 19.987 | 64.490 → 50.353 | 21 |
| Angular | 2.267 → 2.168 | 9.088 → 7.547 | 41.023 → 32.337 | 50 |

The existing Spacewars combat/match runner uses 30-second workloads, including
loose-off controls. These are single pairs, so small differences are not a
replicated performance claim. Collapse-enabled Picade results:

| Scene | Shape | Mean before → after | P95 before → after | Worst update before → after |
| --- | --- | ---: | ---: | ---: |
| Combat | Round | 1.003 → 1.015 | 3.337 → 3.362 | 17.236 → 16.240 |
| Combat | Angular | 2.373 → 2.368 | 6.440 → 6.367 | 98.203 → 95.028 |
| Match | Round | 8.438 → 8.050 | 18.230 → 17.277 | 55.330 → 49.258 |
| Match | Angular | 8.498 → 8.063 | 20.613 → 18.367 | 50.662 → 39.315 |

The kiosk was paused before/after each Picade run. Temperature endpoints were
79.4–82.3°C; CPU0 reported 1.5 GHz and undervoltage alarms were zero.
These endpoint readings cannot exclude intervening thermal throttling. The
measurements exclude rendering and do not establish rendered 60 FPS. Rare
packing spikes remain, particularly in Spacewars' Angular block-terrain case.

Capacity also remains separate from CPU headroom: Round seed 42 still refuses
three terrain releases at 192 grains, retaining their material. A separate
desktop 256-grain probe reduced that to one refusal, but mean update cost rose
from 0.358 to 0.437 ms (about 22%) against the optimized 192-grain workload.
Its changed trajectories also leave 18 rather than 21 grains. Increasing the
pool is not part of this deployment; the raw probe is in the measurement record.

The client and CLI were deployed to `sw-picade.local` and their hashes verified.
Live checks exercised Round through a full barrage and quiet tail, plus Angular
impacts. The device is left paused on a fresh Round/collapse-on barrage.
[Deployment and live samples](data/dirt-performance-picade-live-20261006.txt)
record the installed build and service state. PR #174 remains unchanged.

## Packing around actors — 2026-10-04

A small crater exposes a missed placement: the previous recovery could return
only two of three grains beside an actor, although exhaustive enumeration finds
room for all three. Recovery now spends unused search budget on narrower
exclusions around a blocked surface tile, keeping its earlier valid plan as a
fallback. Both smooth surfaces and grain shapes accept all three in the flat
and planetary-gravity tests. The eight-plan ceiling and movement limits remain
unchanged. Repeated identical surface checks within that query are reused;
final simulation hashes match the version without that reuse.

The tests also cover the opposite case: a narrow bay physically holds the
contact proxies but has no legal whole-cell placement, even for a subset. Those
grains remain loose. Moving the enclosing obstacles clears the space. Separate
simulation tests exercise a blocked grain returning after an actor moves, with
retained damage and cloned replay, for both shapes, all three surfaces and flat
or planetary gravity. Together with the existing game tests, 254 tests pass.
Strict Clippy passes with `--no-deps` for shared physics and Scorched; including
dependencies encounters an existing `nonminimal_bool` in unchanged
`engine-terrain/src/additions.rs`.

The [frozen inspector](shared-loose-terrain.md#frozen-packing-inspection--172) now
supports `--omit-body` and marks which attempted plan was actually selected.
The captured 50-grain Angular pile still accepts zero with tank 11 present,
and all 50 when that tank alone is omitted. That comparison proves the tank
influences the result; it does not prove there is no valid tank-present packing.
Large dense piles remain a limit of this bounded search.

![Frozen query with tank 11 present: red additions intersect the tank](screenshots/dirt-actors/tank-present.png)

![The same frozen query with tank 11 omitted: all 50 grains fit](screenshots/dirt-actors/tank-removed.png)

The baseline below is the immediately preceding supported-frontier/retry-cache
pass, rather than the older PR baseline. Desktop collapse-enabled loose counts:

| Seed | Round before → after | Angular before → after |
| --- | ---: | ---: |
| 42 | 17 → 21 | 85 → 50 |
| 4242 | 78 → 42 | 134 → 134 |
| 777 | 35 → 35 | 46 → 46 |

Small-case improvements do not guarantee better whole-scene outcomes: an earlier
deposit changes subsequent contacts and shell impacts. The Round seed-42 result
regresses, while Angular seed 42 and Round seed 4242 recover more space. All six
revised runs stop releasing further bank cells in their final 30 seconds.

[Full measurement record](data/dirt-actors-20261004.json) and
[per-second traces](data/dirt-actors-traces-20261004.jsonl.gz) retain 32 final paired
runner executions, source/executable hashes, and the separate comparison before
within-query reuse. These are single before/after workload runs, not repeated
performance distributions. Scorched uses 60 seconds of barrage plus 60 seconds
of quiet; Spacewars uses its existing 30-second combat and match cases.

Picade, seed 42, collapse enabled; times exclude rendering:

| Scorched shape | Loose before → after | Mean update ms before → after | P95 ms before → after | Quiet-tail mean ms before → after |
| --- | ---: | ---: | ---: | ---: |
| Round | 17 → 21 | 3.067 → 4.048 | 9.784 → 12.792 | 0.369 → 0.548 |
| Angular | 85 → 50 | 2.422 → 2.377 | 6.839 → 6.918 | 1.139 → 1.010 |

Round takes about 32% more average update time in this changed workload. Angular
returns more dirt with similar cost. This is not a general performance win.

Spacewars Picade results (the record also includes unchanged loose-off controls):

| Scene | Shape | Collapse | Loose before → after | Mean update ms before → after | P95 ms before → after |
| --- | --- | --- | ---: | ---: | ---: |
| Combat | Round | On | 35 → 35 | 1.063 → 1.055 | 3.425 → 3.470 |
| Combat | Angular | On | 1 → 1 | 2.404 → 2.461 | 6.734 → 7.307 |
| Match | Round | On | 104 → 104 | 8.437 → 8.431 | 20.119 → 20.107 |
| Match | Angular | On | 58 → 53 | 7.664 → 8.549 | 18.170 → 20.861 |
| Match | Angular | Off | 45 → 6 | 6.879 → 6.115 | 17.027 → 16.220 |

The kiosk was paused before/after each measured run. Temperature endpoints were
72.5–79.9°C, CPU0 reported 1.5 GHz and undervoltage alarms were zero. Endpoint
readings cannot exclude intervening throttling. All Scorched runs conserved
material and passed full replay; corresponding desktop/Picade final hashes
matched in both games. One completed runner was excluded after a transient DNS
failure prevented its post-run check; that final pair was rerun successfully.
Enabled-grain trajectories can change with collapse off as well as on. Collapse
remains optional, and these physics timings do not establish rendered 60 FPS.

The new client and CLI were deployed to `sw-picade.local`, with installed hashes
verified and the kiosk active with zero restarts. In the live Round check,
Rest 28s showed 47 loose grains, 922 returned cells, 30 impacts and zero capacity
rejections. The Angular barrage was checked too. These live captures are not
the headless seed-42 workload. Rendering remains a separate limit: the captures
show 32 FPS / 60 UPS at Round rest and 16 FPS / 56 UPS during Angular impacts.
[Deployment and live samples](data/dirt-actors-picade-live-20261004.txt) record the
fresh Round/collapse-on barrage left paused for review. PR #174 remains unchanged.

![Live Round pile after a complete barrage and 28 seconds of rest](screenshots/dirt-actors/picade-actors-rest.png)

## Stable piles and retry cost — 2026-10-04

The next working-tree pass builds recovery proposals from cells that already
satisfy the collapse slope rule, then validates the complete added surface as
before. The frozen Round case now accepts 32 of 34 grains and the Angular case
accepts all 48, where both previously exhausted eight surface checks without a
deposit. Movement limits, the 64-grain allowance and the eight-check ceiling are
unchanged. Successful ordinary placements keep their original order.

Unchanged failed plans can also reuse their rejection instead of rebuilding the
same surface every half-second. Exact current collision dependencies, terrain
revision, gravity samples, group order and recovery eligibility all participate
in this check. Moving or removed blockers reopen the search. Successful plans
always run fresh clearance queries. [Shared behavior and counters](shared-loose-terrain.md#ownership-and-the-tick-boundary).

[Raw measurements and source/binary identities](data/dirt-stability-20261004.json)
and [per-second traces](data/dirt-stability-traces-20261004.jsonl.gz) retain 32
runner executions: 20 desktop and 12 Picade. The baseline is packing runtime
`5d02c6d`; the candidate is the uncommitted follow-up on `52f9e18`, identified by
the source manifest. These are single paired runs, with three desktop Scorched
seeds and seed 42 repeated on the Picade. Scorched uses 60 seconds of barrage and
60 seconds of quiet; Spacewars uses its existing 30-second combat/match cases.

Picade, collapse enabled, seed 42; times are milliseconds per physics update:

| Shape | Loose before → after | Mean before → after | P95 before → after | Quiet-tail mean before → after |
| --- | ---: | ---: | ---: | ---: |
| Round | 63 → 17 | 5.635 → 3.142 | 27.924 → 9.722 | 2.639 → 0.390 |
| Angular | 48 → 85 | 4.663 → 2.539 | 16.546 → 7.005 | 2.180 → 1.217 |

This is about 44–46% less average update time in these two runs. During their
quiet tails, 201 Round and 205 Angular group retries reused an unchanged failure.
Worst individual steps still reach 63.824 ms and 41.229 ms respectively. These
measurements do not include rendering. The kiosk was paused before/after each
run; endpoint temperatures ranged from 76.4–82.8°C, CPU0 read 1.5 GHz and the
undervoltage alarm read zero. Endpoint readings cannot rule out intervening
thermal throttling, so this is an observed device comparison rather than a
controlled-clock microbenchmark.

Desktop collapse-enabled final loose counts show why this remains an experiment:

| Seed | Round before → after | Angular before → after |
| --- | ---: | ---: |
| 42 | 63 → 17 | 48 → 85 |
| 4242 | 156 → 78 | 158 → 134 |
| 777 | 36 → 35 | 70 → 46 |

All six desktop cases cost less on average, and none releases more material
during its final 30 seconds. More loose grains in one case can still be more
expensive for contacts or reduce pool headroom; fewer packing retries alone do
not resolve every placement problem.

Spacewars consumes the same changes. Its Picade collapse-enabled results are:

| Scene | Shape | Loose before → after | Mean update ms before → after |
| --- | --- | ---: | ---: |
| Combat | Round | 35 → 35 | 1.086 → 1.129 |
| Combat | Angular | 72 → 1 | 2.638 → 2.566 |
| Match | Round | 66 → 104 | 9.217 → 9.021 |
| Match | Angular | 92 → 58 | 11.431 → 8.266 |

Its sampled work counters report no reused failures: exact motion invalidates
that evidence in these moving scenes. Supported recovery still changes packing,
with mixed outcomes. Collapse stays off by default.

Collapse-off state hashes are identical before/after in both games. All Scorched
runs conserve their starting material and pass full replay; corresponding
desktop/Picade hashes match in both games. Validation passed 126 shared-physics,
33 terrain, 61 Terrain Lab, 9 Scorched, 18 Spacewars terrain and 3 actor tests.
The actor checks cover walking, landing and flag destruction/reclaim in both
shapes and collapse settings. New tests compare memoized and uncached simulation
state and exercise blocker removal/movement, shape replacement, gravity changes,
terrain edits, cloning, stable additions and retained cell damage.
Strict Clippy passes for `engine-rapier` and Scorched Earth on Rust 1.94. The
broader Spacewars invocation reports ten existing lint findings in unchanged
files, including `unnecessary_unwrap`, `collapsible_if`, and
`field_reassign_with_default`; that strict check is not green. Rust 1.89 formatting
and release builds for desktop, AArch64 and the Yocto client pass.

![Supported recovery accepts 32 grains while retaining clear, stable additions](screenshots/dirt-stability/round-supported.png)

The candidate was deployed to `sw-picade.local` and exercised through a complete
Round barrage/quiet tail and an Angular barrage, both with collapse enabled.
The different live hills retained 87 loose grains at Rest 28s, with 903 returned,
30 impacts and no capacity rejections. The existing 2× raster renderer remains
well below 60 submitted frames/sec during these checks; simulation-update
improvements alone do not resolve rendering cost.
[Live samples and exact deployed hashes](data/dirt-stability-picade-live-20261004.txt)
record the active kiosk with zero restarts. The device was left paused at a fresh
Round/collapse-on barrage for review.

![Live Round pile after the barrage and 28 seconds of quiet](screenshots/dirt-stability/picade-stable-rest.png)

## Packing recovery measurements — 2026-10-04

[Full before/after runs and binary hashes](data/dirt-packing-20261004.json) and
[per-second traces](data/dirt-packing-traces-20261004.jsonl.gz) cover 54 executions.
The comparison is PR #171 runtime `b1c6a58` versus packing runtime `5d02c6d`, with
Rust 1.89.0/release and the same seed-42, 60-second barrage plus 60-second tail.
Desktop Scorched values use three serial repetitions; Picade and other benchmark
timings are single-run comparisons. The kiosk was paused during device timing.

After #171 merged, this work was rebased onto `main` at `08e730f`; its runtime
commit is now `e0a262a`. The shared physics/terrain crates and the Scorched Earth,
Spacewars, and Terrain Lab source trees are unchanged by that rebase. These
measurements and the Picade deployment retain their original build revisions
and binary hashes.

Successful ordinary placements are preserved. A failed group that remains quiet
for 1.5 seconds can try bounded alternative cells; an eight-surface-check limit
caps work for that group. With collapse enabled, new deposits must also satisfy
its local gravity/repose rule. That prevents a deposit/release cycle, but changes
which piles can pack. [Shared-layer details and frozen inspection commands](shared-loose-terrain.md#frozen-packing-inspection--172).

Picade whole physics-update measurements, milliseconds; all rows conserve 10,393
cells and pass full replay with hashes matching the desktop:

| Shape | Collapse | Loose before → after | Mean before → after | P95 before → after | Quiet-tail mean before → after |
| --- | --- | ---: | ---: | ---: | ---: |
| Round | Off | 36 → 0 | 2.429 → 1.222 | 9.340 → 4.418 | 0.871 → 0.203 |
| Angular | Off | 52 → 0 | 2.602 → 1.475 | 8.745 → 5.065 | 1.386 → 0.103 |
| Round | On | 0 → 63 | 2.690 → 5.591 | 9.740 → 27.756 | 0.163 → 2.596 |
| Angular | On | 163 → 48 | 5.152 → 4.461 | 20.082 → 15.516 | 4.805 → 2.061 |

The collapse-off desktop means also improve: Round 0.223→0.112 ms and Angular
0.252→0.138 ms. Standard packing is better in these scenes; collapse remains a
mixed experiment. Round/collapse regresses, and the new collapse-on tails retain
grains whose recovery searches hit their work limit. It would be incorrect to
call this complete settling for all scenes or a general performance win.
Worst Picade steps still reach 36.445 ms (Round/off), 32.616 ms (Angular/off),
73.145 ms (Round/on), and 65.846 ms (Angular/on). These are physics-update costs,
not rendered frame timings, and no 60-fps guarantee follows from the mean.

Spacewars uses the same recovery planner. In its 30-second three-planet match,
collapse-off leftovers improve from 105→64 Round and 87→45 Angular; ordinary
combat retains 26 and 17. With collapse on, combat changes 66→35 Round and 9→72
Angular, while the match changes 110→66 and 48→92. All retain their material and
match desktop/Picade hashes. Existing terrain, fragment, mining, impact, and
Spacewars terrain runners preserve all non-timing results in 22 desktop cases;
the eight repeated-edit/Spacewars terrain cases also match on the Picade.

The captured regression below isolates packing around a tank and excluded grains.
Its original shrinking plan accepted none; the bounded recovery accepts 22 of
64 without expanding through another body. The first attempted surface is shown
above the later accepted subset. Pink boxes
identify blockers; the actual added polygons determine clearance.

![First attempted packing surface with blocked additions in red](screenshots/dirt-packing/first-plan.png)
![Accepted subset with clear added surface in green](screenshots/dirt-packing/accepted-plan.png)

Remaining work is better search under the repose constraint and fewer repeated
checks of unchanged blocked piles. Keep the current work and grain limits while
using the frozen cases to distinguish genuine lack of room from search failure.

Runtime `5d02c6d` was deployed to `sw-picade.local` for this comparison. The live check exercised both
shapes, collapse on/off, a complete barrage, ordinary firing, and restart with
the existing 2× raster renderer. Its different hills retained four loose grains
18 seconds into the quiet tail; complete recovery above is a benchmark result,
not a promise for every scene. [Live status samples and deployed hashes](data/dirt-packing-picade-live-20261004.txt).
The device was left paused at a fresh Angular/collapse-off barrage for review.

![Live Picade after the barrage and 18 seconds of quiet](screenshots/dirt-packing/picade-packing-rest.png)

## Collapse measurements — 2026-10-04

[Raw data, binary hashes and paused-device checks](data/dirt-slumping-20261004.json)
and [per-second diagnostic traces](data/dirt-slumping-traces-20261004.jsonl.gz)
retain 35 runner executions from runtime `b1c6a58`, with pre-slumping comparison
source `9327948`. Both use Rust 1.89.0/release/fat LTO; the Pi runner uses the static
CRT command below. Scorched Earth runs seed 42 for 120 seconds: 60 seconds of
bombardment and 60 seconds of rest, with full replay. Desktop values are medians
of three serial runs (worst is the largest step); Picade values are single-run
smoke measurements. All times are milliseconds per simulation update.

| Host | Dirt | Collapse | Runs | Mean | P95 | Worst | Tail mean | Final loose |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Desktop | Round | Off | 3 | 0.226 | 0.879 | 5.043 | 0.087 | 36 |
| Desktop | Round | On | 3 | 0.247 | 0.805 | 6.719 | 0.015 | 0 |
| Desktop | Angular | Off | 3 | 0.252 | 0.793 | 3.687 | 0.142 | 52 |
| Desktop | Angular | On | 3 | 0.518 | 2.313 | 5.831 | 0.501 | 163 |
| Picade | Round | Off | 1 | 2.261 | 8.249 | 40.745 | 0.824 | 36 |
| Picade | Round | On | 1 | 2.543 | 8.597 | 54.996 | 0.152 | 0 |
| Picade | Angular | Off | 1 | 2.491 | 7.668 | 28.936 | 1.329 | 52 |
| Picade | Angular | On | 1 | 4.946 | 19.436 | 47.022 | 4.628 | 163 |

All four modes conserve 10,393 cells and reproduce their final hashes on desktop
and Picade. Round with collapse sheds 45 bank cells, returns 1,030 cells in total
(including cells released more than once), and finishes with no loose material.
Angular sheds 23 bank cells, returns 801, and finishes with 163 obstructed grains
and nine pending bank checks. It rejects one impact; the other modes reject none.
Neither enabled mode releases further bank cells in the final 30 seconds. Angular
therefore exposes a packing/clearance stall rather than perpetual yielding. The
48-cell shedding ceiling defers 412 Round and 920 Angular transactions across the
run; those are retry counts, not material loss.

This is useful visual and diagnostic progress, **not a general performance or
settling win**. Angular's Picade P95 exceeds the 16.7 ms update budget; peak steps
reach 55 ms even for Round. Changed terrain also changes subsequent impacts and
contacts, so these are whole-workload comparisons, not isolated grain-shape costs.
Collapse remains off by default. Next tuning should address obstructed angular
packing and impact/edit spikes without growing the grain budget or deleting dirt.

Spacewars' existing 30-second combat/match runner also conserves material with
both shapes and both settings. In the combat case, collapse changes final loose
counts from 26→66 (Round) and 17→9 (Angular); in the match case, 105→110 and 87→48.
Its Picade mean/P95 changes from 0.581/2.038→0.713/2.201 ms for Round combat,
1.172/4.539→0.965/3.514 for Angular combat, 7.671/17.957→7.214/15.947 for Round
match, and 7.330/18.287→8.992/19.022 for Angular match. These single runs reinforce
that the tradeoff depends on the evolving scene. Full rows and diagnostics are
in the raw data; these timings exclude frame rasterization.

With collapse disabled, all non-timing results match the pre-change build in
28 desktop cases across repeated edits, fragments, mining, impacts, existing
Spacewars terrain and loose-terrain benchmarks. The eight repeated-edit and
Spacewars terrain cases repeated on the Pi also match. Single-run timing noise
prevents a strong unchanged-performance claim. Pi temperature endpoints span
70.1–76.9°C, reported CPU0 frequency stays at 1.5 GHz, and undervoltage reads zero;
endpoint probes do not exclude intervening throttling. The kiosk stayed paused.

Validation passed: 120 engine-rapier tests, 61 Terrain Lab tests, nine Scorched
Earth tests, 18 Spacewars terrain tests, three actor/flag lifecycle tests with
collapse both on and off, three client tests, and the display test on both
renderers. Strict Clippy for engine-rapier/Scorched Earth and workspace formatting
passed. Bank tests cover local gravity, source motion, damage conservation,
fragment/pool admission, bounded tracking, clone continuation and a quiet tail.

## Current Picade review build

Runtime `b1c6a58` is deployed to `sw-picade.local`, verified after the live checks
with service PID 2346, active state and zero restarts. Client SHA-256:
`9bf8925b0672c6e8151394ecbb164c6c8ce43ec03b37927e9c22f52d07bcf3f1`;
CLI SHA-256: `970fb7c88423601fef4889226ba5d8f88fc258054b2e855c1375424ccee5fae5`.

The live pass exercised both shapes, collapse and barrage, a completed barrage
and resting tail, return to the ordinary duel, and host restart. It leaves a
fresh **Round / collapse on / barrage** comparison paused; Resume starts it.
Changing shape/collapse restarts the same scenario seed. Host Restart restores
the defaults. [Paused review state](screenshots/scorched-earth/picade-collapse-ready.png)
and [return to the ordinary duel](screenshots/scorched-earth/picade-collapse-off-duel.png)
are captured too.

![Angular during the live barrage](screenshots/scorched-earth/picade-collapse-angular.png)

![Round during the live barrage](screenshots/scorched-earth/picade-collapse-round.png)

![Round at 28 seconds into rest](screenshots/scorched-earth/picade-collapse-rest.png)

The live smoke run uses launcher-selected terrain, without pinning the headless
benchmark seed. It still has 81 loose cells after 28 seconds of rest: complete
settling is not a general result. The existing 2× raster setting is retained;
[three live status snapshots](data/dirt-slumping-picade-live-20261004.txt) report
17.9, 19.4 and 28.3 submitted FPS during Angular fire, Round fire and Round rest,
respectively, at 59.6–60.1 simulation updates/sec. These short snapshots
include rendering and are distinct from headless timings. Rendering and blocked
packing both remain follow-up work.

## Shared mechanics

The scenario owns hills, gravity, tanks, shell trajectories, health and controls.
It calls the existing [shared loose-terrain layer](shared-loose-terrain.md):

1. A shell sweeps through the canonical physics world each fixed update, so
   fast shots collide with terrain, tanks and loose grains.
2. At impact, `PreparedRelease` plans the affected fields before changing them.
   Admission covers the complete event. `LooseTerrain::commit` transfers removed
   cells into conserved grains and detached material fields.
3. `RadialImpulse` throws nearby loose material from where the shell struck,
   and kicks tank hulls from where it bursts. A tank's kick comes out of its
   share of the payload. Rapier supplies gravity and contact response in the
   same world as the terrain.
4. `LooseTerrain::settle` returns eligible quiet groups to existing terrain
   through the ordinary deposit boundary. Published geometry and collision
   shapes update together, with actor clearance checked by the shared layer.

There is no second soil solver or Scorched-specific deposition algorithm. New
improvements to the shared layer can benefit this scene, the lab and Spacewars.
The flat scene is also a small consumer to exercise before adding the Clock
event in [#132](https://github.com/aortez/space-wars/issues/132).

The default pool is 192 grains; the headless runner accepts 1–512. Detached fields
are capped at 64. A release that cannot fit is rejected atomically and reported
on screen. Existing material is retained, including offscreen dirt. Combat damage
and tank knockback still apply, so a full pool does not make tanks invulnerable.

This is bounded rigid-grain behavior, not a calibrated soil model. Whole-cell
deposition can leave ledges, a settled pile may remain loose, and sustained fire
can exhaust the pool. Cohesion, stress-based slope failure, shock propagation, compression,
fluids and napalm remain later work. The driving pass adds basic native traction
and local CPU repositioning; additional weapons, sound and broader round
progression remain outside this slice.

### Host-owned duel

[`host::HostedDuel`](../scenarios/scorched-earth/src/host.rs) runs the same
`Duel` used by standalone `ScorchedState` in a borrowed `PhysicsWorld`.
Attachment inserts the hills and two CPU tanks without stepping the world.
Each fixed tick has three parts:

1. `prepare_step` prepares CPU commands, surface drives and impact-motion capture.
2. The host combines those drives with its other actors and advances the
   canonical world once at `1 / FIXED_HZ` seconds.
3. `finish_step` prices the tanks' contacts, then resolves swept shells,
   craters, collapse and deposition. The host then consumes `impacts()` and
   `contacts()` before the next preparation clears them.

The host reserves an exclusive ID range and `Budget::required(config)` before
attachment. Budget counts cover the existing grain and fragment limits, both
hulls and optional running gear, and one compound collider per terrain chunk,
including temporary source/destination overlap during material commits.
The collider reservation conservatively permits every cropped fragment to have
as many chunks as the original field; it does not allocate empty colliders or
increase the simulation's workload. Invalid configuration, occupied IDs or an
insufficient allowance are refused before insertion. A consumed ID is not reused
within a duel; namespace exhaustion refuses further material releases.

Hosts can set `Placement::terrain_width` (193–2049 half-unit columns) and
`spawn_x` in native coordinates. Wider fields stretch the hill profile
horizontally without stretching tanks or cells. Reserve their chunks with
`Budget::for_terrain`; attachment rejects the ordinary field's smaller allowance.
The maximum shot speed grows with the square root of the width ratio, so its
ballistic range grows with the field. Native standalone defaults stay unchanged.

`Placement::reserved_grains` withholds grain, body and collider slots from blasts
for later loser conversion. `conversion_ids()` exposes the matching reserved
tail of the namespace. The host owns bodies it creates there and their cleanup.
The host performs conversion; Clock uses this reservation for its ending.

Placement maps native coordinates into host units using an origin and a uniform
scale between 0.5 and 8, with positive Y upward. Shell retirement bounds stay in
native coordinates; exposed poses, barrels, shells and impacts use host units.
Collision geometry, dirt cells, linear velocities, support probes and material
forces scale together. Time and angles stay unchanged, densities stay fixed,
and masses therefore scale with area. Sprung tanks also scale their joint forces
and torques. The host's world pulls straight down at Scorched's gravity times
the scale, as the duel's own world would, so the duel's bodies fall as they do
at home. `attach` refuses any other pull with `HostError::Gravity`, and so does
each step while the world pulls otherwise. The host retains its solver
settings and must collect contact events (`collect_events: true`) so `Weapons`
rounds detect impacts; `attach` refuses a world without event collection with
`HostError::Configuration`.
Arbitrary gravity directions and planetary driving remain outside this
boundary.

`set_driving(false)` and `set_firing(false)` permit a physical settling phase.
Stopping fire leaves existing shots alive under the exported `MAX_SHELLS` and
`SHELL_LIFETIME_TICKS` limits. While fire is held, each tank's next shot waits
with it, and a driving CPU drives on instead of stopping to aim, so a host can
let the tanks take their range before the first shot.
`ScorchedConfig::first_to_fire` names the tank whose first shot is due at once;
the other's comes five seconds later. Tank motion, real hull/wheel bounds,
each tank's bodies (`tank_bodies`), a sprung tank's wheels (`running_gear`),
support, health,
barrels, terrain ownership, grains and world-space shells are readable without
advancing the simulation. `retire_tank` preserves the final hull pose and source
identity for airborne-shot bookkeeping. `retire` cancels the remaining owned
state, including wheel joints, and is idempotent; unrelated bodies survive.
Inspect `material_balance` before retirement to audit conserved dirt.

Each swept hard hit publishes its collider, world-space point, incoming velocity
and stable shot source, with the source's ledger, the work each tank's armor
took and the energy that bodies outside the material model stopped, in
Scorched's units. Native tank/terrain processing has already happened when the
host receives it. A host material adapter must route only its own targets and
consume each hit once. `finish_step_with` puts the host's own
[recipients](design/material-sources.md#scorched-tanks) in the shells' way:
tissue that a shell passes and a burst reaches, which the host keeps and is
charged through, and bodies that stop a burst's energy. The duel sees them at
its own scale, so each loses the share of its capacity the same shell would
cost it at scale 1. Clock supplies none yet, and `finish_step` supplies none.

The tanks' [contacts](#armor-and-contacts) are priced in a world where
`host::capture_contacts` has turned on contact capture and speculative
arrivals. Neither changes the physics. In a world without them, contacts cost
nothing. Clock turns them on for its Tanks fights.

- The duel binds its tanks and its terrain before each step, and makes the
  step's one call to the engine's contact charges in `finish_step`. A host
  doesn't call them itself.
- `contacts()` lists the tanks' new impacts, and `contact_diagnostics()`
  counts what was refused or left unpriced.
- A host with surfaces of its own binds their colliders to loading regions
  and declares them through `finish_step_among`, as the engine's
  `ContactSurfaces`: each one's region, thickness, depth and radius, in world
  units. The duel sees them at its own scale, as it does recipients, so each
  loses the share of its capacity the same contact would cost it at scale 1.
  That holds for every impact the call prices, those between two of the
  host's surfaces too. The host learns of its charges through `absorb` alone.
- A duel takes the same knock at any scale. Its own surfaces are its
  materials at the placement's scale: stiffness, strength and toughness times
  the scale, and volumes times its cube. A tank the law fails is dead at any
  scale: a charge that takes all the scaled armor has left takes all the
  armor has left.
- In a world with Clock's solver settings and a length unit several times
  the scale, the same knock costs the same to within a few percent.
- Capture can't be turned off again, and with it a world clones through a
  snapshot of itself, as Spacewars' worlds do.

A host can share the duel's world with scenery: bodies that rest on the hills
and the dirt but stay out of the fight. A collider whose only membership is
`host::SCENERY` rests on the terrain and the grains, and pushes them as any
body would, but the tanks' hulls, wheels and fired shell bodies never touch it,
and none of the duel's queries meet it: plotted trial sweeps, support probes
and drive checks pass through it. Bursts push only the duel's own grains and
chunks, so they leave scenery where it lies, though it falls into a crater dug
beneath it. Every other host body stays in the fight.

Clock's fallen digit cells take part in the fight. A host that declares
`Recipient::Unmodeled` circles gets each body's stopped energy in
`Impact::intercepted`, part of the total in `unmodeled`. Only the struck
body gets the direct hit. Each piece can spend its own share on the same
push as loose dirt via `Placement::debris_impulse`. Clock puts the rest
of a direct hit into a visible crack.

A host can also call `set_ground_strikers` with the range of its bound
bodies that can chip the fixed bank. This is off by default. The duel uses
the strongest new impact by work on the ground above the shared 6 m/s
threshold. The work buys at most 16 cells at the rock's toughness and the
ground's thickness. The cut follows the contact inward using the same
patch as a falling clump. Shells finish against the solved terrain first.
If a shell changed the bank or the whole release cannot fit, the bank
keeps its cells and the hit expires. Slumping and settling follow as usual.

Clone `HostedDuel` together with its canonical world for a same-build replay
checkpoint. `observe` retains the standalone diagnostic payload in duel-local
coordinates; it is not a serialized restore format. The host tests compare 1,200
ticks of seeded standalone/shared observations for Round and Angular dirt,
including driving, damage, cratering and deposition. They also exercise foreign
shot obstacles and supports, scenery that the tanks and shells pass through,
repeated rigid/sprung cleanup, capacity and gravity refusal, reserved
conversion IDs, phase ordering and replay after removing a firing tank
with a shell airborne. For contacts they throw one tank into the other at
scales 1 and 3, drop a host's trunk on a tank at both, run a world without
capture and retire tanks and duels with their regions.

## Repeatable development

```sh
cargo test --locked --profile ci -p scenario-scorched-earth
cargo test --locked --profile ci -p engine-client --bin engine-client \
  client_scenarios::scorched_earth
cargo test --locked --profile ci -p scenario-spacewars deposited_flag_footing

cargo run --locked --release -p scenario-scorched-earth \
  --example scorched_benchmark -- --shape angular --seconds 30 --seed 42 --replay
cargo run --locked --release -p scenario-scorched-earth \
  --example scorched_benchmark -- --shape round --seconds 30 --seed 42 --replay
cargo run --locked --release -p scenario-scorched-earth \
  --example scorched_benchmark -- --shape angular --seconds 30 --seed 42 --cpu-driving --replay --diagnostics

SPACEWARS_KEEP_FUNCTIONAL_ARTIFACTS=1 xvfb-run -a \
  cargo test --locked --profile ci -p engine-client --test ui_control_functional \
  scorched_earth_launch_pause_restart_and_both_renderers -- --ignored --nocapture
```

The duel runner emits JSON with whole-step mean/P95/maximum time, body/contact
and grain peaks, shots, impacts, rejected releases, deposition and material
balance. Audits, observation hashing, replay and rendering are outside the timer.
`--replay` repeats the full seeded run and compares observation hashes every
second. The result describes this workload; it is not a rendered FPS claim or a
guarantee of cross-platform physics lockstep. After a tank loses, existing shells
and material continue simulating but the tanks stop firing; a longer duration
therefore measures the same duel followed by settling, not endless combat.

Simulation tests cover both grain shapes, repeated release/deposition, clone
continuation, capacity rejection, loss of tank support, fast swept shells, reset,
bad input and the full `u64` seed range. Client tests cover keyboard/controller
parity, disconnection, narrow-window framing and both render paths. The display
test launches, fires, verifies visible displaced dirt, pauses, restarts and
returns to the launcher on both renderers.

The accompanying Spacewars regression completes the flag lifecycle from #51:
claim a deposited footing, blast it away, observe neutralization, let material
return, then require a fresh full claim. Returning dirt never restores ownership
by itself. Both Round and Angular exercise that path.

## Initial Picade deployment and presentation

The scene was deployed and exercised on `sw-picade.local` on 2026-10-04. Live
checks covered launcher selection, both grain shapes, repeated firing, taking
control of the second tank, aim/power, Demo, pause and restart. The final device
state is a fresh Angular round in the pause menu, with Demo off. The service was
healthy with zero restarts after deployment.

Runtime source is `43d1128`. The deployed client SHA-256 is
`e892a13133466a97f8bae911fb45e029a096acc57599cf67e25d701aa31731a3`;
the CLI is `970fb7c88423601fef4889226ba5d8f88fc258054b2e855c1375424ccee5fae5`.
The client was built before committing those sources, so its embedded revision
is `83a0fca0604c-dirty`; the deployed binary hash is the exact identity used for
these live checks.

The [live timing snapshot](data/scorched-earth-picade-live-20261004.txt) reports
26.1 submitted FPS and 59.9 simulation updates/sec at a 1024×768 viewport with
the existing **2× raster scale** (2048×1536 internal image). Its 120-sample window
averages 6.13 ms of simulation per callback (2.08 updates/callback), 1.01 ms of
scene creation and 16.16 ms of render preparation; these units differ from the
one-update headless measurements. Detailed KMS profiling was enabled on the
device. The screenshots and CLI checks are a short live smoke run, not a
steady-state rendered benchmark. This scene does not yet achieve 60 rendered
frames/sec with these settings; rendering and impact spikes remain work to do.

![Round dirt on the same Picade hills](screenshots/scorched-earth/picade-round-impact.png)

## Simulation baseline — 2026-10-04

[Raw results and build/host metadata](data/scorched-earth-20261004.json) retain all
16 runs. Both executables use Rust 1.89.0, release/fat LTO and one codegen unit
from source `43d1128`. Desktop is a Ryzen 7 9800X3D; the Picade is a Raspberry Pi
4 Model B Rev 1.4. The AArch64 runner uses static CRT linkage:

```sh
cargo +1.89.0 build --locked --release -p scenario-scorched-earth \
  --example scorched_benchmark
RUSTFLAGS='-C target-feature=+crt-static' cargo +1.89.0 build --locked --release \
  --target aarch64-unknown-linux-gnu -p scenario-scorched-earth --example scorched_benchmark
```

Each run simulates 30 seconds at 60 Hz with a 192-grain budget and replay enabled.
Seed 42 has three repetitions per host/shape, alternating Round/Angular order;
seed 4242 has one per host/shape. Runs are serial. The table reports the median
of run means and P95s, and the worst individual step across repetitions, all in
milliseconds. The one-run seed 4242 values are smoke measurements.

| Host | Seed | Shape | Runs | Mean | P95 | Worst step |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| Desktop | 42 | Round | 3 | 0.266 | 0.720 | 4.922 |
| Desktop | 42 | Angular | 3 | 0.409 | 1.181 | 5.061 |
| Desktop | 4242 | Round | 1 | 0.396 | 1.430 | 4.391 |
| Desktop | 4242 | Angular | 1 | 0.471 | 1.958 | 4.008 |
| Picade | 42 | Round | 3 | 2.862 | 7.556 | 41.958 |
| Picade | 42 | Angular | 3 | 4.128 | 11.366 | 40.352 |
| Picade | 4242 | Round | 1 | 4.152 | 12.405 | 37.146 |
| Picade | 4242 | Angular | 1 | 4.738 | 16.374 | 35.040 |

The kiosk remained paused throughout the retained Picade runs, verified before
and after every run. Earlier measurements with an idle launcher were discarded:
its 30-second autostart policy could add bot-game load. Target temperature
endpoints were 67.7/73.5°C, CPU0 frequency 1.5 GHz, undervoltage alarm 0 at both
endpoints. These endpoint probes do not rule out intervening thermal changes.

All retained runs preserve every material cell, pass same-build replay, and
produce matching desktop/Picade final observation hashes for all four seed/shape
cases. None reject a blast in this 30-second workload. At seed 42, Round returns
159 cells and ends with 71 loose; Angular returns 135 and ends with 131 loose.
Both produce 11 impacts. Round costs less for this evolving duel, which does not
isolate per-contact shape cost: the piles and later collisions differ.

This workload is smaller than the existing multi-planet Spacewars stress run;
its lower mean is not evidence that the shared solver became faster. No shared
physics implementation changed in that initial Scorched Earth baseline. The earlier
[existing-benchmark comparison](shared-loose-terrain.md#picade-benchmark-comparison-2026-10-03)
remains the integration baseline. The Picade's occasional 35–42 ms steps and
the live rendering cost above are explicit follow-up performance targets.
