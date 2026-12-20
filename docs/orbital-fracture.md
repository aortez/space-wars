# Orbital Fracture

Can a tank hit one side of a ridge hard enough to lift dust on top?
In the **solid ridge** run, 13 of 16 marked grains lift. Remove a
half-metre strip of rock between the impact and the crest and none lift.
The two shots arrive with almost the same energy.

This is a local, two-seat experiment on the turning planet from
[Orbital Siege](orbital-siege.md). It shares the impact, fine-grain and
cutting code with Scorched. The normal matches and bot policies are unchanged.

## What to try

Open the workstation copy of `orbital-fracture.html` offline or watch
`orbital-fracture.mp4` for the three side-by-side comparisons. Each button
under **Compare** resets the simulation and supplies inputs for seven
seconds. **Run demo** repeats the selected opening. A vehicle stays on
its opening until you take control of it. **Reset** gives you both seats.

1. **Across the ridge** is easiest to see at ¼ speed. Watch the mint
   grains through the close-up camera. Both tanks raise the barrel from
   15° to 25° and fire at 48 m/s on tick 16. Both hits deliver about
   1,207 kJ to the rock. Around tick 25 the highest grain on the connected
   ridge is about 20 cm clear of the surface. The crest beyond the gap
   stays still. The gap extends down to the road, so the route through
   the base is too long for this short pulse.
2. **The last pulse** starts with the tank cutter selected. At tick 59
   two cells have broken through and the third has 5% durability left.
   One more pulse frees a 33 t slab. Its fall chips the edge. On the
   road, 16 of the 48 fine grains settle into a new solid cell.
3. **Under the roof** uses the same overhang as Crag. A 40-pulse tank
   cut and a single ship shell both free it. The cutter releases 352.75 t
   and produces 32 grains. The shell releases 347.25 t at first, fills
   all 384 fine-grain slots and throws 24 full-size clods. The tank
   shifts about 5.5 m after the cut and 3.3 m after the blast. Both
   frames survive these runs. The old Crag opening still crushes a
   stationary tank.

**Peak mass** measures the greatest total detached solid mass in flight
or on the ground. **Shaken** counts resting grains lifted by the last
impact. **Fines** counts individual grains still in the world, including
those at rest. **Packed** counts cells made from fines since reset.
The thin bar under the tank's armor measures frame integrity.

### Offline controls

| Control | One player | Two players on one keyboard |
| --- | --- | --- |
| Choose seat | Tab or click a seat | P1 ship, P2 tank |
| Ship steering, thrust, brake | A/D, W, S | A/D, W, S |
| Ship reverse, close wings | X, C | X, C |
| Ship weapon, fire | J, Space | Q, Space |
| Tank drive, brake | A/D, release to brake | J/L, release to brake |
| Tank pan, power | Left/right, down/up | U/O, K/I |
| Tank weapon, fire | J, Space | T, Enter |

Use **P** to pause, **.** to step, **V** or the small view to swap
cameras, **F** to repeat a demo and **R** to reset. **2P** starts a
manual game for two. To try the ship cutter, reset the ridge, take
the ship seat, select the cutter and hold thrust and fire together.
The starting orbit keeps a coasting ship out of reach on this pass.
A straight approach can cut five cells. Watch your remaining charge.

### Native client

```sh
SPACEWARS_ORBITAL_SIEGE=seam cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

Choose `ridge`, `rift` (the gap), `seam` or `pillar`. The split view
waits for input and both seats are manual. Use the [native controls](orbital-siege.md#native-client)
with **Space** for the ship cutter and **T** to switch the tank between
cannon and cutter. **Home** fires the selected tank weapon. **R** restarts.

## What moves the dirt

The weapon solver reports how much kinetic and payload energy reached
the struck surface. The trial saves the contact in that body's local
coordinates and applies the work once, at the next terrain update. A
network of springs between occupied cells carries compression and
shear. During compression a moving surface can push a grain resting
on it. The grain takes momentum from the supporting cell. The pulse
spends its remaining work on cracks, subdivision and relative launch
speed. The crest color marks the initial grains for observation and has
no effect on their motion.

Both seats carry a 52 m cutter with 78 kJ per reset. Each pulse spends
0.125 kJ, even on a miss. A breakthrough spends another 10.5 kJ.
The first solid face stops the beam, including a tank or clod in front
of the rock. Fine grains and flying shells let it pass. Each intact
cell takes 20 pulses at a steady aim. Switching weapons preserves charge.

A half-metre cell weighs 0.25 t. It can leave as one clod or as 16
grains, each 12.5 cm across. Each inherits the velocity of its release
point. The sun and planet pull on the moving grains. Quiet time is
measured relative to the rotating surface. Packing requires 18 quiet
ticks and a connected path of support to the ground. Every six ticks
the trial can pack one compatible group into a clear cell. A later
hit can excavate that cell again. Some grains stay loose or escape.

The impact wave covers about seven metres in 56 internal steps. This
models a short shock. [Orbital Load](orbital-load.md) tests what happens
when the weight of the rock or a tank keeps a crack growing after the
shock has passed. The planet's orbit and spin are prescribed.
The trial allows 384 live fines and 384 ordinary clods. An impact
keeps surplus material coarse. A cutter that cannot place a complete
group of fines leaves the cell intact and spends only its pulse.
The trial has no atmosphere, liquid weapons or automatic bot control.

## Repeat the checks

```sh
cargo run --locked --profile ci -p scenario-spacewars --example fracture
cargo test --locked --profile ci -p scenario-spacewars --lib terrain::fracture
cargo test --locked --profile ci -p engine-client --bin engine-client client_scenarios::surface_sortie::siege
```

At all 42 one-second samples the browser and native runs agreed on the
example's measurements. Solid cells plus ordinary clods plus one cell
per 16 live grains stayed constant within each run. A separate
30-second browser-engine exercise at each site mixed steering, weapon
changes and repeated fire. Material counts balanced at each one-second
check. The six original Orbital Siege traces reproduced their previous
sampled output. All measurements used the workstation.

In a warmed Node run of the browser physics, 95% of 2,520 steps took
at most 9.67 ms. One step exceeded the 16.67 ms frame budget, reaching
27.82 ms during the ship-shell roof run. That run alone took 12.04 ms
at the 95th percentile. These timings exclude drawing, frame export
and diagnostic scans. Pi timing is deferred.
