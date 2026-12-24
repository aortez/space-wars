# Orbital Landslide

A bank of soil can stop a boulder and still bury a tank's gun. Try
**Landslide → Deep → 77 pulses** in the offline Terrain Lab player.
The same scene is available in the manual desktop lab. Ordinary matches
don't load it.

## Follow a clod

Run the demo and select **Bank T199**. Each marker takes you one tick
before the event. Press **.** to step. The first collision is between
the falling summit and a loose clod. The summit hits the rock underneath
two ticks later. **Block** and **Slope** show the two sides of that
second impact.

Watch the short trails on the yellow clods. Each spans ten ticks in the
rotating valley. A clod turns pink while its centre is past the blue
line, 1.5 m to the right of the valley origin. The first crosses at
T219. A clod hits the tank at T225 and the gun meets soil at T227.
By T260, 11 clods weighing 2.75 t are beyond the line and five are
above the tank. The boulder never hits the tank in this run. The gun
is still obstructed 30 seconds into an extended run.

For a different outcome, choose **Crack T107** and **Play from T106**.
The cutter has removed three cells. Press **P** to stop cutting there
and watch the summit hold. Repeat with **+1 pulse** before **P**.
The extra pulse weakens the neck enough to release 23.5 t at T108
without removing a fourth cell. With 81 pulses, four cells come out
and six loose clods end up above the tank.

## How much soil is in the way?

These runs use the same rock, tank, seed and 77 cutter pulses. Each
lasts 600 ticks at 60 Hz.

| Bank | Initial loose soil | First soil hit on tank | First rock hit on tank | Impulse of first rock hit |
| --- | ---: | ---: | ---: | ---: |
| Empty | 0 t | None | T271 | 24.42 kN·s |
| Thin | 16.75 t | T226 | T286 | 8.68 kN·s |
| Deep | 20.50 t | T225 | None | — |

The gauge measures the loose mass currently beyond it. Its reading can
fall as soil rolls back, packs or gets cut. A crossing alone says little
about damage. Even with the fixed laser off for the entire run, one clod
rolls past at T166 and packs at T236 without hitting the tank. The
76-pulse control has no crossing or tank hit.

## Recover the tank

**Dig out** starts the tank laser at T280 with 78 kJ. Nineteen pulses
leave both obstructing clods intact. Pulse 20 at T299 cuts the first
into 16 dust packets. Around 2 m of barrel still lie beyond the first
obstruction. Pulse 40 cuts the next clod at T319, leaving 52 kJ.
The sight samples before firing, so the clear barrel first registers at
T320. Three clods remain above the tank. A clear barrel says nothing
about a projectile's path farther out.

**Get clear** gives every driver 195 ticks of throttle. Compare starting
at T250, T220 and T150. The tanks cross the 10 m line at T407, T377
and T307 respectively. The late starter carries three clods above it
at T600. The early starter avoids a soil hit entirely.

Select **Drive T220 → Pack T529** and step once. Twenty-five clods
become terrain together. The mint squares mark the new ground. At T600
the original 82 clods occupy three places. There are 55 loose bodies,
26 new cells in the planet (6.5 t) and one cell attached to the
boulder. The new ground stays in the planet's collision field and
can be dug up again.

## What moves the bank

This experiment replaces the shelves from [Orbital Rockslide](orbital-rockslide.md)
with a short 45° ramp. After the tank warms up, the lab places seven
or nine staggered rows of loose half-metre cells at rest relative to
the rotating planet. Each weighs 0.25 t. The ordinary contact solver,
cutters and settling pass take over. The presets supply player inputs.
No extra impulse launches the soil.

The bank records the first positive normal impulse between an original
clod and a terrain fragment or the tank. It tracks loose fill by body
and packed fill by material in the planet's field. A clod counts as
above the tank when its centre lies within 1.7 m horizontally of the
chassis centre and more than 0.5 m higher in the valley frame. That
measurement includes flying clods. Use the gun obstruction and contact
markers to tell what actually touches the tank. This is partial burial
with coarse clods. It does not model a continuous fluid or fine soil
pressure.

## Run locally

From the repository root, start the two-seat lab with

```sh
SPACEWARS_ORBITAL_SIEGE=landslide cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

Use `landslide-thin` or `landslide-empty` for the other banks. Aim the
fixed cutter with Up and Down and hold Z to cut. Drive with keypad
4 and 6. Hold Page Down to aim with 4 and 6 and set power with 8 and 5.
Home fires, T changes weapon and R restarts. In this view cyan dots
mark packed fill.

Run the measured inputs with the commands below. Substitute
`--landslide-thin` or `--landslide-empty` for the other comparisons.
Keep any captured output outside the checkout.

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib -- siege::slide
cargo run --locked --profile ci -p scenario-spacewars --example orbital_fault -- --landslide
```

## Verification and cost

All 27 ten-second runs conserve material. Native and WebAssembly builds
agree on the events and counts for all 16,200 ticks. Tank coordinates
differ by at most 0.00000382 m per axis. One obstruction reading differs
by 0.0591 mm or less in the Thin run starting at T220. The 27 earlier
example traces and the previous Rockslide and Shatter comparisons
replay byte for byte.

Forty repeated native steps per event on the workstation measured
median thread CPU times of 9.3 ms for the bank impact, 23.8 ms for the
rock hitting the slope and 4.3 ms for the soil hitting the tank. The
second event exceeds a 16.7 ms frame even before drawing. A headless
WebAssembly sweep over the nine Deep runs measured 5.0 ms median and
9.8 ms at the 95th percentile for the simulation thread. These are
workstation measurements only. Device timing is deferred.
