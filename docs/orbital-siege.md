# Orbital Siege

A ship and a tank share one moving Spacewars planet. Try **A moving target**.
Shoot the tower as it falls and see how far the tank moves with its brakes on.
The second gun changes the encounter even when it never hits the ship.

This local trial follows [Planetfall Duels](planetfall-duels.md). It runs
`SpacewarsScenario` with a single free-flying ship, a crewed tank and a
material planet. The normal match, training and bot policies stay as they are.

## Play offline

Open the workstation copy of `orbital-siege.html`. The large and small
views show the same simulation. Click the smaller view to swap them. The
surface camera turns with the road. The orbit camera keeps the axes fixed.
The short dotted lines show aim. Moving launchers and gravity affect the
actual flight.

Each site starts paused. Pick either opening under **Compare** to run it.
**Run demo** repeats the selected opening. The demos stop at seven seconds.
Use **P** to pause or resume and **.** to step one tick. Driving, steering,
aiming or firing takes over that vehicle. The other seat keeps its opening
until you take it over too. **Reset** puts both controls in your hands.

| Control | Ship | Tank |
| --- | --- | --- |
| A / D | Turn left or right | Reverse or drive forward |
| W / S / X | Thrust, brake or reverse | |
| C | Close wings while held | |
| Left / Right | | Pan through vertical |
| Up / Down | | Adjust launch speed |
| J | Switch cannon and beam | |
| Space | Fire | Fire |

**Tab** or the seat buttons switch vehicles. The tank brakes when you
release drive. Its gun pans independently of the motor, from 5° on the
right to 175° on the left. The white meter shows frame integrity. The
colored meters show health.

**2P** restarts the site for one keyboard. P1 flies with the ship controls
above and **Q** for weapon selection. P2 drives with **J/L**, pans with
**U/O**, changes power with **I/K** and fires with **Enter**.

## Six openings

The two runs at each site differ by one control decision. The openings
supply inputs only. All quoted times start after the 90 settling ticks.
The comparison uses seed 7 at 60 Hz.

* **Crag**. The ship fires into the support on tick 1. A 353.5 tonne roof
  comes loose. With the brake on, the tank has full armor on tick 120 and
  loses its frame to compression on tick 121. Driving right for the first
  203 ticks clears the edge with both armor and frame intact.
* **Pass**. The tank fires left at 52° above its local horizon and 48 m/s.
  It strikes the coasting ship on tick 83, taking its health from 100 to
  89.92. Fire the ship's cannon on tick 1 and recoil carries it clear. The
  ship's shell hits the ground and the tank round misses.
* **Spire**. The ship's cut frees 74 tonnes. The falling tower pushes the
  braked tank about eight metres along the road. Fire back at the falling
  tower on tick 40 and the shell bursts on tick 43. The tank loses about
  one point of armor and moves about one metre. Measure displacement in
  the rotating road frame after seven seconds.

## Native client

From this branch run

```sh
SPACEWARS_ORBITAL_SIEGE=crag cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

Choose `crag`, `pass` or `spire`. The native view is split between the ship
and the ground. The opening waits for input. Both seats are manual. **R**
restarts. P1 uses the Spacewars ship controls, with **K** for cannon,
**Space** for laser and **J** for wings. P2 drives with **Num 4/6** and
fires with **Home**. Hold **PageDown** to pan with **Num 4/6** and adjust
power with **Num 8/5**. On a second pad use the left stick to drive,
the right stick to aim and **X** to fire.

## What the trial measures

The planet follows a prescribed 260 m orbit and turns at 0.08 rad/s.
Its reference radius is 40.25 m and its mass uses the shared surface
gravity rule. The ship starts with the planet's drift plus the circular
speed at 92 m from the centre. Both bodies pull on the ship from there.
The trial uses Surface Sortie's 8 m/s cannon recoil. Classic's 200 m/s
kick would immediately send the ship away from this small world.

The two materials use half-metre cells. A cannon cut can disconnect a
solid, which gets its own motion and colliders. In this trial those
colliders also carry loads into the shared tank frame. A small grain
cannot become a press just because it shares the fragment ID range.
Landing impacts can break off more material and loose angular grains
can settle back onto moving terrain. **Peak mass** tracks the maximum
total mass of independent solids. **Chipped** and **Settled** count
events, while **Loose** counts the cells still in flight or at rest
outside the solids.

The trial has a 384-grain limit. A full pool can refuse a release. The
planet's orbit and spin do not recoil. The anchored terrain remains solid
until cut free. See [Orbital Fracture](orbital-fracture.md) for fine dust,
impact waves through attached rock and a cutting laser for each seat.
The tank seat here has no walking pilot or dismount sequence.

## Repeat the checks

```sh
cargo run --profile ci --locked -p scenario-spacewars --example orbital_siege
cargo test --profile ci --locked -p scenario-spacewars --lib siege::tests
cargo test --profile ci --locked -p engine-client --bin engine-client client_scenarios::surface_sortie::siege
```

The example prints one sample per second for all six openings. The
browser build matched the native ship health, last live tank position
along the road, peak detached mass and material counts at those samples.
Across all six, the sum of solid and loose cells stayed constant. A
separate thirty-second run at each site checked that sum once a second
with repeated steering and firing. Measurements were on the workstation.

Across the six openings, a warmed WebAssembly build under Node took
4.51 ms at the 95th percentile and 6.74 ms at most for a physics tick
on this workstation. That covers 2,520 ticks and excludes drawing,
initialization and audits. Pi timing remains unmeasured.
