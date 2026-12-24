# Washout

Can the current finish a cut that the shell only starts? Washout is an
optional erosion experiment in the [Dam trial](spillway.md). The starting
ground, water stores, shells and gravity are the same in both runs.
To try driving through wet deposits or displacing water with falling
debris, see [Mud Run](mud-run.md).

## Try it

```sh
SPACEWARS_SCORCHED_TRIAL=dam cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

1. Press **Tab + K** or click **Enable erosion**. This resets the dam.
   Wait for both tanks to land.
2. Hold **Space** until P1's 24 m³ store is empty, about 3.2 seconds.
   Release and watch the slope for five more seconds. Gold specks track
   soil, and mint bars mark new solid cells. Try this once without firing
   any shells.
3. Tap **Tab** for P2. Raise the barrel from 19° to **37°** with **Right**.
   Keep the launch speed at 39 m/s. Tap **Space** once.
4. Watch the step at the top of the cut. A small overflow can wear away
   its support and expose the next layer. Give it twelve seconds. Press
   **Tab + K** and repeat with erosion off.

**T** restarts with the current erosion setting. **J** switches the
selected gun between water and shells. Leaving Dam clears the experiment.
Scour and packing counts are cumulative. The suspension reading counts
sediment samples still travelling in the water. The shell's release
count includes only the material freed directly by its hit.

## What changed in the valley

At seed 7 the full pour alone scoured four cells, moving one tonne of
soil. Three cells formed again, one filling part of the cut and two at
the foot of the slope. Sixteen samples came to rest loose. An 8 m³ pour
without a shell left the slope intact.

The table shows how much of a 24 m³ pour was in the lower basin after
one shot. Both runs use the same inputs. Water can flow back upstream,
so the volume can decrease between readings.

| Elevation | Off, 5 s | On, 5 s | Off, 12 s | On, 12 s |
| --- | ---: | ---: | ---: | ---: |
| 19° | 23.65 m³ | 23.44 m³ | 23.70 m³ | 22.24 m³ |
| 28° | 20.59 m³ | 23.35 m³ | 20.59 m³ | 22.24 m³ |
| 37° | 9.02 m³ | 16.05 m³ | 9.03 m³ | 23.33 m³ |

At 37° both shells struck at a height of 1.13 m and freed 19 cells.
The stream lowered the remaining step from −0.25 m to −2.75 m. Water
reached the orange hull 154 ticks after firing with erosion on, against
175 with it off. With erosion on, 27 cells entered the current over the
whole run. Eight cells packed and the remaining 304 samples came to rest
loose. The farthest sample travelled 13.5 m between column centres.

A separate test copies the scene immediately after one 37° impact and
enables erosion in just one copy. This isolates cutting after the hit
from changes to the slope during the pour. The step still falls by 2.5 m
in the eroding copy.

## How the ground changes

- **Scour.** At each of four water substeps per game tick, the trial
  estimates through speed from the liquid volumes that actually crossed
  the two faces of a column. Speed above 3.4 m/s contributes wear to the
  exposed dirt. Shallow films contribute less. A local sediment load of
  0.10 t/m³ halves the cutting rate. Intact soil needs 6 m of accumulated
  excess travel, and damaged soil needs proportionately less. A cut
  needs active flow and room for all sixteen samples. The ordinary
  terrain release also detaches unsupported pieces.
- **Transport.** A sample weighs 0.015625 t. It moves into the next
  column only in an outgoing slice of water. A repeatable random walk
  mixes suspended samples within each column. The current can lift a
  resting sample above 1.45 m/s. Samples settle at 0.75 m/s in slow
  water. The trial tracks at most 1,024 samples.
- **Deposition.** After 0.45 s on the bed below 0.55 m/s, samples can
  pack. Sixteen nearby samples on the same level can form a supported
  half-metre cell. The game checks the rebuilt collision surface against
  tanks, debris and other bodies before exchanging any samples. Blocked
  sites retain their soil. A later surge can pick it up again. The new
  ground enters the next water step and can itself erode or take a hit.

These thresholds are experimental. Sediment samples follow the water
model and have no individual rigid colliders. Loose accumulations do
not displace water or support a wheel until they pack. A wave can carry
samples through the silhouette of a tank or slab. The solver still sees
only the highest fixed surface in each column. It cannot represent a
submerged tunnel, bank seepage or pressure from moving debris. This
experiment runs on a flat field and has no drowning damage.

## Reproduce the comparison

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example erosion_trial
cargo test --locked --profile ci -p scenario-scorched-earth --lib -- response::tests::erosion
cargo test --locked --profile ci -p scenario-scorched-earth --lib -- response::flood::sediment
cargo test --locked --profile ci -p engine-water --lib -- terrain::tests
```

The [example](../scenarios/scorched-earth/examples/erosion_trial.rs)
waits 90 quiet ticks and fires P1 at 5° and 12.2 m/s for 64, 128 or 192
ticks. At tick 480 from the start of the pour it compares a quiet valley
with shots at 19°, 28° and 37°. Each case runs twice, with erosion off
and on. The water audit includes both supplies, parcels, pools and
drainage. The soil audit includes suspended samples, loose material,
detached pieces and fixed ground. All 48 m³ and 12,416 soil cells
balanced in these runs. Manual input timing can change the results.
