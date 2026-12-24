# Planetfall

A shell knocks dirt off a ridge. Can it fall back, become solid ground on a
turning planet and take the next hit? This local experiment uses the
[Scorched trial](scorched-terrain-trial.md) for its physical round, fracture
and dirt. It runs in an isolated world. Starting Spacewars, Clock or a
Scorched duel still gives the usual game.

## Try the two shots

Open the workstation copy of `planetary-terrain.html` and select **Play demo**.
The wide view follows the planet's center. The close camera follows your
aim and turns with the ground. The arrow in the center of the planet
shows its original north. Gold dots are individual batches of fine dirt.
Hexagons are whole clods. A mint square marks a newly packed terrain cell.

1. The first round strikes the left slope, 4° west of north at 22 m/s.
   Watch the basin on the right. At 2.60 seconds, 16 grains form a solid
   cell there. All 16 started more than two meters from that location.
2. As the planet turns, the demo aims at the new ground. After half a
   turn it fires at 30 m/s. The round hits at 15.92 seconds, opening the
   new cell and dislodging material around it.
3. Reset, leave the aim at −4° and raise the first shot to 30 m/s.
   This time a deposit can form in the other basin. A clod can stop the
   second round before it reaches the new ground.

Drag on the globe or click in the surface view to aim. Left and right
adjust longitude. Up and down change power. **Space** fires, **P** pauses,
**.** advances one tick and **R** resets. **Target deposit** or **L**
sets the longitude of the nearest marked cell. You still choose the power.
Changing spin resets the world. **Take over** keeps the current world.

**At rest** and **Escaping** count grains still in play. Escaping grains
are moving outward beyond two nominal radii with positive orbital energy.
**Packed** counts cells built from fines since reset. **Reopened** counts
those that have since left the main field. A second impact can detach a
whole piece carrying a cell. Only the material audit counts every form of
dirt, including debris beyond the camera.

## Reproduce the physics

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example planet_trial
cargo test --locked --profile ci -p scenario-scorched-earth --lib response::planet
```

The [comparison](../scenarios/scorched-earth/examples/planet_trial.rs) fires
23 first shots with different combinations of aim, spin and speed. It allows
six seconds for a first deposit. It then waits half a turn, or the same
13.1 seconds with spin off, and fires at that position. The launcher gives
the round the nominal surface's tangential speed. It makes no corrections in
flight. Loose material can intercept or deflect the shot.

On the workstation, 17 runs formed a deposit in time. The next round
reopened 13. Two hit clods and two struck crust without reopening the
target. All 23 accounted for 471.5 tonnes. These are selected test shots.
Their frequencies describe this comparison only.

The [regression tests](../scenarios/scorched-earth/src/response/planet/tests.rs)
track the identities and material of the original 16 grains and query the
rebuilt collider after half a turn. They also check gravity above and
below the surface, support on the sides and underside, escape, clearance
in a narrow groove and conservation with the fine pool full.

## How dirt returns

The [trial](../scenarios/scorched-earth/src/response/planet.rs) moves a
kinematic planet at (0.7, −0.3) m/s. The nominal radius is 12.25 m.
Spacewars' spherical gravity solver pulls at 18 m/s² there. Outside the
sphere the pull falls with the square of distance. Inside, it falls
linearly toward zero at the center. Two physics steps per 60 Hz tick apply
the field to rounds, moving fragments, clods and fines. There is no air drag.

Each grain measures speed relative to the moving crust at its own position.
A contact must carry load against local gravity. On a curved surface a
grain can wedge between neighbors that each carry a small part of its
weight. Only touching neighbors can count at such shallow angles.
Packing follows contacts inward to the crust. Grains scattered along a
smooth slope can roll apart and stay loose.

After 18 quiet ticks, 16 compatible nearby grains can build a half-meter
cell against a solid face. A clearance check vetoes the entire transfer
if the rebuilt surface would overlap another body. The cell inherits
material and durability. Its position belongs to the planet's grid.
The same physical contact and fracture calculation can remove it again.

## Limits

The planet's motion and gravitational mass are prescribed. It does not
recoil when matter leaves or returns. There is one source of gravity, one
round at a time and no atmosphere. Each grain represents many fine
particles. The planet has finite grid space. The pools hold 384 fine grains
and 384 whole clods. Escaping grains remain physical and occupy slots.

Three further runs fired 36 rounds each, with spin left, right and off.
All filled the fine pool. Additional broken cells stayed coarse, and
every run kept its original mass. Four rounds came to rest on fines.
Fines exchange momentum without lighting a fuse, so these rounds blocked
the launcher until the shared ten-second lifetime elapsed. Sustained fire
and the fate of escaping matter need further work before use in a match.

[The high quarry](planetfall-quarry.md) adds moving decks, bending
failures and secondary impacts to a separate site on this moon.
