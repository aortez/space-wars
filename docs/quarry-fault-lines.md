# Fault Lines

Fire under the ledge. As the crater opens, a crack turns up through the
red clay and cuts off a pointed wedge. Flip the seam and fire again.
The same hit now leaves 7.5 tonnes more rock attached to the wall.

## Play

Choose **Faults** after [Fracture](quarry-fracture.md) in the
[Scorched terrain trial](scorched-terrain-trial.md). To start there directly, run

```sh
SPACEWARS_SCORCHED_TRIAL=faults cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

Give the tanks a moment to settle. P1 starts with shells at **30°**
and **32 m/s**. Tap **Space** once. Watch for gold marks at the crack
tip. Mint shows an old tip reopening. Orange shows damage from landing.

**Tab + K** or a click on the rock setting cycles through the seven
setups below. **T** resets the current one. **V** goes to
[The Fallen Bridge](quarry-fallen-bridge.md), where a fallen spire
can carry a tank.
**J** switches to a cutting laser. Tap **Tab** to switch tanks and use
**A / D** to drive. The trial stays playable after one tank goes down.

| Setup | What to look for at 32 m/s |
| --- | --- |
| Rise right | Five cuts follow the clay to the top. A 51 t wedge swings up at one end. |
| Rise left | The crack turns the other way. A 43.5 t piece comes down almost level. |
| Sandstone | Without a seam, the crack goes straight up. It frees 47.25 t. |
| Hard band | The blue layer consumes most of the energy. Let P1 reload, then fire again at the same angle. |
| Spur | The 51 t wedge lands on a stone tooth and splits twice. |
| Flat | The same wedge lands on a flat floor. It loses chips and stays in one piece. |
| Lenses | Scattered clay pockets divert the crack. The shot frees 49.75 t. |

**Freed** counts terrain detached by shells. **Split** counts pieces
separated by landing damage. Both record mass at the instant of
separation. A piece can chip, split again or pick up a deposit later.
In particular, the second reading can include rock already counted
in the first. The material audit counts each cell only once.

## Three shots to try

**Reopen a scar.** On Hard band the first shell hits at tick 39 and
leaves a damaged tip at tick 48. The ledge holds for the full six
seconds. Fire again on tick 100. The second shell strikes the crater wall
at tick 142, about 2.06 m farther right. The new crack starts below the
band. At the same time the old tip takes 3.60 kJ from that impact and
reopens. The old crack reaches the surface at tick 145, freeing 47.25 t.
The new crack stops inside the band. Repeat at **31 m/s** and both hits
leave scars without freeing the ledge.

**Split a moving piece.** On Spur and Flat, P2 starts at the same spot
farther to the right. Both shots free 51 t on tick 48. The spur catches
the wedge at tick 116. Seven cuts through the turning stone split off
13 t at tick 129. A later impact breaks off 3.25 t at tick 178. Six
seconds in, the three pieces weigh 28.75, 11.25 and 3.25 t. The flat
floor leaves one 46 t piece. The remaining material is in the debris
and terrain.

**Catch the tank.** On Rise right, lower the shell speed to **31 m/s**.
At the same elevation the shell stays under the ledge longer. It hits
at x = 4.75 m instead of 2.25 m. The crack crosses sandstone and reaches
clay near the top. A broad 60.75 t slab drops almost level and buckles
P2's frame at tick 137. All its armor is still intact. Try driving P2
to the right as the slab comes loose. On Rise left the slower shot
releases 61 t and crushes a parked P2 one tick earlier.

In the offline **Seams** comparison, choose **31**, press **R**, then
press **F** three times, waiting for each pause. At **After the hit**
(tick 61), tap **Tab** to take P2 and hold **D** for about 2.5 seconds.
In the Rise right run P2 escaped with 24.4% of the frame left. Try
switching sides with **B** at the first pause and driving earlier.
In the Rise left run the frame stayed intact.

## How the crack grows

The ledge starts as a continuous field of half-metre cells. The setup
defines the rock and the pit. It supplies no cuts, joints or piece
shapes. Each impact uses the existing short elastic response of the
struck body. During its 56 substeps the solver records the peak strain
energy at each reached cell in a 37 by 37 patch.

1. Set aside 1.1% of the work from a shell or 8% from a hard landing.
   The crater, ejection and dust lift use the rest. These fractions are
   experimental. The peak measurements guide the crack and add no work.
2. Start behind the new crater on the next tick. Advance one row every
   two ticks along the dominant inward axis of the contact. Compare the
   cell ahead with its two diagonals. Prefer more strain, greater
   compliance and less remaining strength. A diagonal costs a factor
   of √2 in the choice of direction. Only cells reached through solid
   rock are candidates.
3. An old notch can concentrate strain at a worn tip. Look for at least
   two open cells behind it with solid flanks, before the new crater
   changes the shape. The most heavily loaded eligible tip can draw a
   share of the same reserve. The estimate uses an elliptical notch
   with a half-cell tip radius. There is no shot counter in this rule.
4. Each point of wear costs 0.015 kJ. Clay starts with 55 points,
   sandstone with 100 and bedrock with 240. A partial cut stays in the
   terrain. A complete cut can release 16 fine grains. Opposing pushes
   separate the grains without adding net drift or spin. The spread
   uses at most 5% of the smaller of local peak energy and wear cost,
   limited by the work still available. When the fine pool is full a
   whole clod can carry the material instead.
5. When a cut disconnects rock, the terrain solver makes physical
   bodies with their actual shapes and inherited motion. The crack
   stops there. A later impact can start another crack in the moving
   body's own coordinates. Unused work dissipates.

This is a local impact model. It allows up to 14 rows of travel per
tip, eight active tips and one reopened notch per impact. The display
retains the last 96 steps. It does not simulate long-range stress
redistribution or gradual bending between impacts. The bridge in
[Fracture](quarry-fracture.md) still uses bending joints. Ordinary
matches, Clock and Spacewars do not enable this trial.

## Repeat the measurements

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example fault_trial -- --trace
```

The example uses seed 7, gives the tanks 90 ticks to settle, then counts
360 ticks at 60 Hz. P1 fires on tick 1 and, in the two-shot run, tick 100.
Manual timing can change the landing. Omit `--trace` for summary rows.
The first release time includes small chips. At 33 m/s these can break
away before the main piece.

Across the 24 runs at 31, 32 and 33 m/s, native and browser simulations
agreed within 0.0001 on the 29 summary fields, 236 crack steps and
final masses, centres and angles of 41 moving rock bodies. The checks
also account for clay, sandstone and bedrock separately and balance
reserved work against wear, scatter, pending work and dissipation.
