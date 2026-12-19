# Mud Run

Can a tank drive out of its own flood? In this optional [Dam](spillway.md)
experiment the water from a breach carries dirt down to the other tank.
A wheel turning in that wet deposit has to work harder. The same wheel
can stir the soil back into the current. A second switch lets pieces of
the dam displace water as they fall.

In [Flooded Quarry](flooded-quarry.md), a slab drops into a full reservoir.
Try the Lift comparison to see how the water changes the rock's motion.

## Play the trial

```sh
SPACEWARS_SCORCHED_TRIAL=dam cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

1. Click **Enable mud** for the drive or **Enable debris** for the wave.
   You can enable both. Each switch resets the valley and enables
   [Washout](washout.md) erosion. **T** resets with the current settings.
2. Let the tanks land. Hold **Space** until P1 has poured all 24 m³,
   about 3.2 seconds. Release and give the water five seconds to settle.
3. Tap **Tab** for P2. Raise the barrel from 19° to **37°** with
   **Right**. Leave power at 39 m/s and tap **Space** once.
4. Watch the advancing waterline meet the wheels and then the hull.
   The debris reading shows how much space the rubble currently takes
   up under water. The amber layer shows saturated soil. Gold dots
   represent sediment samples. Mint bars mark new solid ground.
5. Nine seconds after firing, hold **A** for five seconds. Watch the
   wheels turn and the stirred count rise. Release the key and let
   the grains settle. They can pack into solid ground at clear sites.
6. Switch off the two effects to repeat with erosion alone. **Tab + K**
   turns erosion and both effects off together. Leaving Dam also clears
   the settings. Ordinary matches have neither effect.

## Same inputs, four valleys

The seed 7 comparison holds the controls fixed. The control uses Washout
with its usual water forces, erosion, transport, packing and solid
collisions. Travel measures the horizontal progress of P2's chassis
from the start of the drive. First contact is the first positive hull
immersion after firing, measured at 60 ticks per second.

| 37° shot | Hull contact | Peak displacement | Travel at 2 s | Travel at 5 s | Wheel lifts |
| --- | ---: | ---: | ---: | ---: | ---: |
| Control | 154 ticks | 0 m³ | 2.44 m | 5.19 m | 0 |
| Mud | 154 ticks | 0 m³ | 0.41 m | 4.07 m | 48 |
| Debris | 113 ticks | 2.85 m³ | 2.47 m | 4.06 m | 0 |
| Both | 113 ticks | 2.86 m³ | 0.57 m | 3.27 m | 43 |

The tank bogs down early, then picks up speed. A separate regression
test copies the valley immediately before the drive and switches on
wheel resistance in just one copy. Even with that identical deposit,
the tank in mud makes less progress in the first two seconds. A parked
tank in a third copy leaves the deposit undisturbed by its wheels.

The outcome depends on the breach. At 28° with displacement alone,
the tank travelled 2.93 m against 3.50 m after two seconds, then 5.35 m
against 4.56 m after five. The altered flow can change the ground the
tank has to cross. At 19° the shell detached larger pieces and peak
displacement reached 6.51 m³ with displacement alone.

## What the switches do

**Mud.** Each resting sample contributes one sixteenth of a half-metre
soil cell. Spread over its column, that is 3.125 cm of soil. Only the
layer covered by available liquid counts. The trial measures the area
of each circular wheel within this layer using 32 vertical slices. The
fraction covered sets the rate of damping on translation and spin, up
to 300 per second. Implicit damping limits the isolated impulse to the
wheel's own momentum. The stock motors, brakes and suspension are unchanged.

For each wheel, the greater of horizontal speed and rim speed, weighted
by the covered fraction, accumulates travel. Below 0.15 m/s there is
no stirring. Each 7.5 cm of weighted travel can lift one resting sample
under the wheel. The sample remains in its column until water carries
it away. The count records each lift, including repeated lifts of the
same sample. The normal settling and packing rules still apply.

**Debris.** After the rigid bodies move and terrain changes, the trial
projects loose clods, fine packets and rotating cells of detached slabs
onto a grid with 16 samples per half metre on each axis. Overlaps count
once. The fixed bed clips the occupied area. Full coverage leaves 20%
of the width open to water, an experimental porosity for broken material.
This snapshot replaces the previous one every tick.

Each column has its own water level. For a band with occupied fraction
`f`, each cubic metre of liquid within the band submerges `f / (1 - f)`
cubic metres of debris, up to that band's capacity. The water solver
recomputes the pressure head after every substep. Only liquid moves
across faces. The trial checks the 48 m³ total across both stores,
parcels, pools and drainage, and tracks the original 12,416 soil cells
through every change of form.

## Limits

The layer resists motion but offers no hard footing until it packs.
For wheel cuts and wet bank failure, enable [ruts and slides](ruts.md).

The pressure model treats clods and fine packets as circles, and
detached terrain as rotated squares per occupied cell.
Loose sediment samples, shells and the tanks do not
displace water in this pass. The model retains the existing buoyancy
and drag on clods, fines and vehicles. Detached slabs contribute to
pressure without a matching lift force. Water can flow through rubble.
The single surface per column cannot model an underwater tunnel,
trapped air or a breaking wave. These are experimental settings for the
local flat field.

## Reproduce

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example mud_trial
cargo test --locked --profile ci -p scenario-scorched-earth --lib -- response::tests::mud response::flood
cargo test --locked --profile ci -p engine-water --lib -- terrain::pressure
```

The [example](../scenarios/scorched-earth/examples/mud_trial.rs) runs 90
quiet ticks, pours for 192 ticks and fires at tick 480 from the start of
the pour. The five-second drive starts at tick 1,020. Manual timing can
change the outcome.
