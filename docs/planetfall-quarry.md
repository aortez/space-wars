# Planetfall · The high quarry

A 19.75 t block hangs over two decks on a turning moon. Cut its hanger.
Can the bridge catch it? This local trial combines [Demolition](quarry-demolition.md)
with the [planetary dirt trial](planetary-terrain-trial.md). It runs in
isolation and leaves normal matches alone. To take the controls of
two tanks on a rotating moon, try [Planetfall Duels](planetfall-duels.md).

## Try the one-degree challenge

1. Open the workstation copy of `planetfall.html` offline. Pick **Hold**
   and **Run shot**. Watch the close view as the quarry turns underneath
   the moon in the wide view. A mint square marks dust that packed back
   into solid rock.
2. Let the run pause at 12 seconds. Pick **Fire 29°**. Watch the outer
   end of the upper deck, then the middle of the lower deck.
3. Select **Hold** and **Run shot** again. At the same pause pick **Fire
   30°**. Both rounds hit the upper deck at 28 m/s launch speed. The block
   remains whole in both runs.

At 29°, seven cells break free. The lower deck starts to crack 1.30 s
after launch and splits at 2.63 s. The block falls into the pit. At 30°,
nine cells break free, but the remaining pieces catch the block. Seven
seconds after firing, the block centres are 5.99 m and 12.34 m from the
moon's centre respectively. Try your own shot by changing aim or speed
at the pause. Changing the spin resets the site.

## Same gun, six openings

Use **1** through **6** or the tabs. **Run shot** sets the
aim to −9° and the launch speed to 18 m/s. The moon is already
turning. Positive spin is counterclockwise. The two high sites raise the
arm by 2.5 m. Each comparison runs for twelve simulated seconds.

| Site | Spin (rad/s) | What happened |
| --- | ---: | --- |
| Punch | +0.24 | Contact broke the decks at ticks 46 and 56. Impacts chipped 19 cells. No bending wear. |
| Fracture | −0.24 | The bridge caught the block and carried about 375 kN. Bending wear started at tick 209. The decks split at 324 and 352. The next hard collision chipped rock at 431. |
| Hold | +0.45 | Four levels carried about 330 kN through inversion. Sixteen grains formed one solid cell at tick 522. |
| Cascade | +0.12 | Both decks split under load. The fall chipped another 25 cells. The block reached the floor. |
| Orbit | +0.82 | The free block climbed to about 27 m from the centre and came back to 18 m. |
| Sling | −0.82 | The rotating arm caught the block. It cleared the escape threshold at tick 199 and reached 108 m from the centre. |

Drag on either view to aim. **Left / Right** adjust aim by a degree,
or a tenth with **Shift**. **Up / Down** change launch speed. The sight
marks a radial line. The round inherits the sideways velocity at the
nominal surface and flies freely from 23.25 m out. **Space** fires,
**P** pauses or resumes, **.** steps one tick, **R** resets and **V**
toggles the support overlay. **F** advances to an event or two seconds,
whichever comes first. From a fresh site it fires the selected round.
**Take over** hands playback speed back to you.

## Reading the instruments

White arrows mark loads between pieces. Blue arrows mark loads reaching
the ground. **Load** is the largest incoming slow load on one piece,
excluding its own weight. **Stress** marks the most heavily stressed
section relative to its strength. The square turns red above the limit.
Wear takes time. **Chipped** counts cells released by collisions after
the shot. **Dust** counts live fine grains. **Packed** counts cells made
from them. In flight the gold trail and readouts track the largest free
piece over ten tonnes in the translating moon frame.

The half-metre grid has 0.25 t per cell. The moon has a 12.25 m nominal
radius and surface gravity of 18 m/s². Gravity weakens with inverse
square distance outside and linearly toward the centre inside. Each
60 Hz tick advances two physics steps. Rapier handles free motion.
The strongest fresh rock collision above yield in each step can chip
both sides using their separate shares of collision work.

For slow loads the solver measures rest relative to the rotating ground.
It follows outward-facing contacts and balances each piece on a tangent
at its centre of mass. Apparent weight uses the inward acceleration
remaining after subtracting the acceleration needed to turn with the
moon. Reactions pass through their world contact positions and project
onto the next piece's local vertical.

A jam or a single contact can hold a piece even when this calculation
reports zero. It needs two distinct bearings, ignores lateral thrust
and advances only the worst crack. The drive holds the moon at fixed
spin and drift, so it can give a block energy without recoiling. Escape
means outward motion beyond twice the radius with positive orbital
energy. Future collisions could still change that path. The fine pool
holds 384 packets. Escaping dirt still counts toward the material budget.

## Reproduce on the workstation

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example planetfall_trial -- --trace
cargo test --locked --profile ci -p scenario-scorched-earth --lib planet::tests::quarry
```

The example settles each site for 90 ticks before launch. Its clock
starts at launch. It audits the material totals and geometry every
30 ticks and on recorded events. The six native and browser traces
agreed at 167 checkpoints to 0.001 in the reported units. The tests
also cover a shot from underneath and both follow-up angles.

In one workstation pass with the browser physics module running under
Node, the 95th percentile ranged from 2.04 to 4.28 ms per tick across
the six openings. All 4,320 measured steps took less than 16.67 ms.
This excludes drawing and audits. Pi timing remains unmeasured.
