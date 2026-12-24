# Orbital Rockslide

The lower shelf hits the tank first. It started halfway
down the hill, attached to the planet. The laser never touched it.

This local Terrain Lab experiment puts two shelves below a cuttable
summit. It uses [Orbital Shatter](orbital-shatter.md) for the falling
blocks and [Orbital Fault](orbital-fault.md) for the weight of the
mountain. Ordinary matches keep their existing rules.

## Follow the slide

In the offline player, select **Rockslide**, **Steps** and **77 pulses**.
Select **Crack T107**, then **Play from T106**. The player restores
the state just before the crack. Tap **+1 pulse** once and press P.
Repeat with zero or two taps to compare the three outcomes below.

For the full replay, select **77 pulses** again. At the end, pick
**Second T203**. This shows the instant before the
cyan rock knocks the pink one loose. Press **.** once to see the
separation. Pick **Tank T283** and step again to see what arrives first.

The impact menu lists the tick and incoming mass. Choose **T165**
or **T203**. **Slope** shows the pulse moving through the planet.
**Block** follows the other half of the same impact into the incoming
rock. Drag the slider through the 24 samples. A white ring marks contact
and red marks broken connections. **Exit** returns to the slide.

| Tick | What happened on the stepped slope |
| --- | --- |
| 31 | The fixed cutter fires straight up into the neck of the summit. |
| 107 | The last pulse leaves three cells cut through and one broken connection. |
| 108 | With the cutter off, the remaining connection fails. The 23.50 t summit falls. |
| 165 | The summit strikes the upper shelf at 9.81 m/s. The slope sheds 4.75 t of solid rock in cyan. |
| 203 | That 4.75 t block hits the lower shelf at 10.60 m/s and frees 2.50 t in pink. |
| 283 | The pink block hits the parked tank with a normal impulse of 2.66 kN·s. |
| 335 | The 23.25 t remnant of the summit delivers the strongest hit at 35.12 kN·s. |
| 389 | The summit lands on the far side of the tank. The tank survives. |

At T165 each side of the impact gets 366.15 kJ. Eleven ground cells
break up and a corner weighing 0.25 t separates from the falling rock.
At T203 each side gets 96.82 kJ. Six more ground cells break up and the
cyan rock loses a corner of the same mass. These chips do not count
towards the 7.25 t of additional solid rock freed from the mountain.

## Change one thing

The trials use seed 7 and run for 480 ticks at 60 Hz. The parked
tank starts near x = 4 m. The line across the road is at x = 10 m.

| Terrain | Cutter pulses | Additional rigid rock | Ground cells opened by landings | First rigid hit | Peak impulse |
| --- | ---: | ---: | ---: | --- | ---: |
| Steps | 76 | 0 t | 0 | None | 0 |
| Steps | 77 | 7.25 t | 31 | 2.50 t at T283 | 35.12 kN·s |
| Steps | 78 | 4.75 t | 19 | 23.00 t at T330 | 126.95 kN·s |
| Bare | 77 | 0.50 t | 22 | 16.25 t at T248 | 130.12 kN·s |
| Catch | 77 | 0 t | 8 | None | 0 |

All three cuts on Steps remove three cells. At 76 pulses the summit
holds for the full eight seconds. At 78 the upper shelf breaks free
and the lower one stays put. On Catch, a taller shelf with its support
farther out traps the summit. Its surface still breaks up.

- **Cannon** keeps the 77 pulses and fires one round at T61. At
  **Aim 42**, 3.50 t comes free at T74, before the 23.50 t summit
  falls. The tank takes a hit from 23.25 t at T316.
- **Get clear** holds the throttle for 195 ticks. A T300 start takes
  hits from the pink and amber rocks and crosses at T463. A T235 start
  avoids the pink rock, takes a hit at T354 and crosses at T392.
  A T210 start crosses at T367 without a rigid rock touching the tank.

## What the colors measure

The shelves are ordinary cells in the planet field on a 45° slope.
There is no timer for separation. The material solver decides how
much of each shelf remains connected. A landing must approach faster
than 2 m/s. At most one ground contact per tick, the one with the
largest estimated energy loss among the contacts examined, drives
the two fracture calculations.

Amber marks a direct release. When a landing frees solid terrain, each
new body gets the incoming body's depth plus one. Cyan marks depth one
and pink marks depth two or deeper. Splits keep their parent's depth.
The mass counter records the new bodies at the instant the ground pulse
releases them. Loose cells, fine particles, later gravity failures and
pieces split off an already falling body stay out of that counter.

The tank reading uses the largest positive normal impulse on the first
tick with a rigid fragment contact, then tracks the largest individual
contact over the run. Wheels count. The tank damage model evaluates the hit separately.
The counter excludes dust and loose particles.

## Run locally

From the repository root, start the manual two-seat lab with

```sh
SPACEWARS_ORBITAL_SIEGE=rockslide cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

Use `rockslide-bare` or `rockslide-catch` for the other slopes.
The left view covers the hill and the right view follows the valley.
Small dots show the generation of each rock. Aim the fixed cutter
with Up and Down and hold Z to cut. Drive with keypad 4 and 6.
Hold Page Down to aim with 4 and 6 and set power with 8 and 5.
Home fires, T changes weapon and R restarts.

For the measured inputs, run the example with `--rockslide`, `--bare`
or `--catch`. Each prints nine runs. Keep the output outside the checkout.

```sh
cargo test --locked --profile ci -p scenario-spacewars --lib -- siege::slide
cargo run --locked --profile ci -p scenario-spacewars --example orbital_fault -- --rockslide
```

## Verification and cost

The three profiles conserve material throughout all 27 runs. Each tick
checks the material count, cutter accounts and refusal counters. In the
two-step release the test also checks that the work given to the ground
and the falling block adds up to the estimated loss. The earlier 27
example traces and the two Shatter comparisons replayed byte for byte.

In a cannon run on Catch the two builds originally disagreed about the
rebound at T344. Rockslide now evaluates the sine and cosine used to
project both contact velocities at double precision before rounding.
The original trials retain their own rotation rule. Over 12,960 native
and WebAssembly samples the maximum tank position difference on either
axis was 0.00000382 m. The remaining recorded fields agreed at float32
precision.

On a busy workstation, two batches of 40 repetitions from cloned
pre-impact states gave median native thread CPU times of 27.7–28.7 ms
at T165, 29.2–30.2 ms at T203 and 32.8–33.4 ms at T389. Across the nine
stepped runs, WebAssembly simulation without drawing took a median
5.8–6.0 ms of thread CPU time per tick and 15.0–15.3 ms at the 95th
percentile. Scheduling added substantial wall time.
The heavy impacts exceed a 60 Hz frame budget. Device timing is still
open.
