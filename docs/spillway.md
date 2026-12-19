# Spillway

How high can you hit a dam and still flood the valley below it? In **Dam**,
the sixth section of the [Scorched terrain trial](scorched-terrain-trial.md),
the green tank pours water onto a slope. The orange tank can fire a shell
into the bank that keeps it dry. Only this local trial has the water gun.

## Play the trial

```sh
SPACEWARS_SCORCHED_TRIAL=dam cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

1. Let the tanks come to rest. Hold **Space** on P1 until the jet runs
   out, about 3.2 seconds. Release. Watch the wave run up the bank and
   back down. Give the water another five seconds to settle.
2. Tap **Tab** for P2. Leave the gun at 19° and 39 m/s and tap **Space**.
   Watch the cap break away, the debris hit the valley floor and the
   water reach the wheels. The centre reading counts water in the lower
   basin. It can go down again as the water sloshes back.
3. Press **T** and repeat with P2 at 37°. Now try the same high shot
   with just a second of water from P1. Look for the step left by the
   shell and compare its height with the waterline.

**J** switches the selected gun between water and explosive shells.
Each tank has its own 24 m³ store. **Left / Right** adjust elevation,
**Up / Down** change launch speed, **A / D** drive and **V** changes
section. A change of load preserves the gun's reload time.

The comparison below uses the default bed. To try [Washout](washout.md),
press **Tab + K** in Dam. This restarts the scene and lets the current
cut and rebuild the ground. Press the same keys to return to Spillway.

## What controls the flood

Each tick at 60 Hz, a clear barrel can launch 0.125 m³ from the moving
muzzle. The parcel inherits the pivot velocity. Both tanks share a limit
of 256 parcels in flight. A blocked barrel or a full flight budget spends
no water. Drops travel under 18 m/s² gravity. The first one lands on the
slope about six metres left of centre. A jet that hits the vertical face
of a step feeds the near side.

The shared water solver uses one 0.5 m column per terrain column, with a
unit depth into the screen. The highest fixed solid cell sets the bed.
The intact bank is 2 m wide, with a crest 4.5 m above the upstream floor.
The valley floor is another 3 m lower. After a blast or deposit changes
the terrain, the bed changes under the existing column volumes. The next
step moves water according to the new pressure differences. The same
rules apply to a miss, a nick in the crest and a deep cut.

Pooled water applies buoyancy and drag to the tank hulls, wheels, shells,
loose clods and fine grains. The hull can submerge without losing health.
The brakes kept the orange tank within about 10 cm of its starting
position in the default comparison. A test duplicates the wet scene
and removes the water from one copy to isolate its effect on motion.

## Reproduce the comparison

```sh
cargo run --locked --profile ci -p scenario-scorched-earth --example dam_trial
cargo test --locked --profile ci -p scenario-scorched-earth --lib -- response::tests::flood
cargo test --locked --profile ci -p engine-water --lib -- terrain::tests
```

The [example](../scenarios/scorched-earth/examples/dam_trial.rs) starts
at seed 7 with 90 quiet ticks. P1 fires at 5° and 12.2 m/s for 64, 128
or 192 ticks. Eight seconds after the first pour starts, P2 either stays
idle or fires a single shell at 39 m/s. Each comparison starts from the
same saved state for that pour. The table shows the volume pooled past
the downstream face of the original bank five seconds later.

| P2 shot | 8 m³ pour | 16 m³ pour | 24 m³ pour |
| --- | ---: | ---: | ---: |
| No shot | 0 | 0 | 3 mL |
| 13° | 7.97 m³ | 16.00 m³ | 23.44 m³ |
| 19° | 7.81 m³ | 15.94 m³ | 23.65 m³ |
| 28° | 3.16 m³ | 12.15 m³ | 20.59 m³ |
| 37° | 0 | 55.4 L | 9.02 m³ |
| 43° | 0 | 0 | 3 mL |

At 19° the shell freed 24 cells and detached three larger pieces. With
the full pour the wave touched the orange hull after 84 ticks, or 1.4 s,
and eventually covered it. At 37° the shell freed 19 cells. The step
left behind held the small pour and let part of the deeper one through.
The 43° shot cleared the bank. The trace in both full, intact runs came
from the first wave briefly overtopping the crest. Manual timing can
change the result.

The two stores, flying parcels, pools and water drained off the map
accounted for all 48 m³. Solid terrain, detached pieces, clods and fine
grains separately accounted for 12,416 cells, or 3,104 tonnes of soil.
The water rendering omits films thinner than 2 cm. The accounting keeps
them.

## Limits

The water follows a single surface over a stepped bed. It immediately
follows a lowered floor, even across a deep drop. It cannot run through
a tunnel under a roof. Detached slabs and moving bodies do not displace
water. The jet interacts with terrain and pooled water in flight. It
does not knock tanks over directly. The supply adds no chassis mass
or recoil. Explosions reshape the bed without applying a pressure pulse
to the water. With erosion off, flow can carry loose grains but cannot
erode fixed cells.
The trial uses a flat field with downward gravity. Curved planetary
basins and device timing remain untested.
