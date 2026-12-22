# Orbital Escape

A tank shoots the pillar holding up a rock overhang. The slab tips onto
the tank, crushes the frame with all 100 armor points left, then digs
into the road. In a second run the driver gets away. Only the motor
input changes.

This local Terrain Lab trial follows [Orbital Chain Reaction](orbital-chain-reaction.md).
In that trial the falling pieces excavated the road but missed the tank.
Moving the gunner closer led to glancing hits and blocked shots. Even
direct contact with the roughly 20-tonne summit left the frame intact
in the openings tested. Here a two-metre pillar carries a 25-metre-wide
rock cap with chamfered corners. The terrain uses the same intact rock,
gravity, rotating planet and tank as the previous trial. The fixed
cutter stays off.

## What happens when the driver stays

At 60 ticks per second the gun pans right for 28 ticks from 5°. It
fires once at 23.67° and 48 m/s. Times below come from seed 7.

| Tick | Observation |
| ---: | --- |
| 61 | The tank fires at the top of the pillar. |
| 64 | The round strikes the pillar. |
| 65 | The blast ejects 26 cells, or 6.5 tonnes. The first overloaded face opens. |
| 67 | The third face breaks. A 474.5-tonne slab comes free under gravity. |
| 348 | The slab makes its first rigid contact with the tank. The frame is intact. |
| 365 | The frame absorbs 911.9 kJ in one transfer window. It has 28.8% left. |
| 392 | The frame fails after absorbing 1,280 kJ. Armor is still at 100. |
| 406 | The first ground impact after the loss opens 15 cells. |
| 495 | Four landings have opened 46 cells in total. |

The slab initially rests on the damaged pillar. It takes more than
four seconds to tip far enough to hit the vehicle. The tank receives
a blow, then carries a sustained load between the roof and running
gear. The frame records the entire 1,280 kJ as sustained compression.
The armor meter alone would give the driver no warning.

The [pressure trial](orbital-pressure.md) explains the existing frame
model and its 4.8 MN yield force. This lab measures loaded contacts on
both faces, including the wheels. A high force at one face may just
move or rotate the tank. The frame can absorb work only when the load
passes through it over a completed transfer window. Earlier contacts
with loose material can register on the roof sensor. The **Hit** marker
requires a positive normal impulse from a rigid piece of terrain.

## A tick on the brake

Each driving preset requests full forward drive for 255 ticks, then
brakes. The table stops at ten seconds. A late drive can still be in
progress at that point. The no-shot control pans the gun and keeps the
brake on. It leaves the pillar standing.

| First drive tick | First rigid hit | Frame at T600 | Result |
| --- | ---: | ---: | --- |
| Parked | 348 | 0% | Crushed at T392 |
| 120 | None | 100% | Clear by 0.99 m |
| 168 | None | 100% | Clear by 0.77 m |
| 169 | 356 | 100% | Glancing hit, then clear by 0.72 m |
| 186 | 352 | 54.7% | Still under the slab |
| 301 | 339 | 49.4% | Still under the slab |
| 302 | 339 | 0% | Crushed at T346 |
| 308 | 340 | 91.1% | Still under the slab |

The T301 and T302 starts put both tanks in contact at the same tick.
Their first normal impulses are close, 123.27 and 122.17 kN·s. The
difference develops as the rock settles onto the running gear. The
later T308 start also survives the ten-second observation, so these
runs establish no single deadline for survival.

The driver can also change the outcome by braking. Starting at T168,
switch from `Escape::Drive(168)` to `Escape::Park` on the first brake
tick. Braking at T318 after 2.5 seconds of drive leads to a crush at
T354. Braking at T348 after three seconds leaves 75% of the frame
intact under the slab at T600. Holding for the preset 4.25 seconds
avoids contact entirely.

**Gap** is a measurement along the rotating road. Project the chassis
and both wheels onto the road axes. Clip the largest detached block's
rectangle and polygon edges to the full height of that vehicle. The
gap runs from the rightmost point of this slice to the leftmost point
of the tank. It excludes the decorative barrel and turret. A positive
gap proves separation from the measured rock at that instant. Negative
values indicate horizontal overlap, which can occur without contact.
There is no reading when the rock is above the tank or the tank is
gone. A gap can close again. The table uses the last reading at T600.

## Try the escape

In the offline player, press **Run demo** and choose **Drive T120** to
compare with the parked tank. Try **At the edge** and **Pinned** for
the one-tick comparisons. Set **Drive at** to a tick between 68 and
600 and press **Try it**. **Take wheel** pauses just before that input.
Hold D to drive, release to brake or use A to reverse. Select a marker
and step with the period key. **Play from T…** lets you change the
next input. Use **Shell** to inspect the 24 pressure samples from
the impact on the pillar.

From the repository root, run the native trial with

```sh
SPACEWARS_ORBITAL_SIEGE=escape cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The opening waits at T60. Home fires. Keypad 6 drives forward and
4 reverses. R resets. Use `escape-edge` or `escape-late` to let the
opening fire and pause at T167 or T300, just before the driver acts.

Run the nine comparisons with the following command. Keep its output
outside the checkout.

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_fault -- --escape
```

## Verification and cost

The example conserves all 21,635 cell equivalents in every run. Four
presets reach the 384-packet limit for fines. Material that cannot
become fine dust can stay coarse. No terrain release was refused.

The two native traces agree byte for byte. Across 5,400 ticks the
offline WebAssembly simulation matches the recorded fields exactly
except for tank position, within 0.000004 m per axis. The previous 27
example traces and ten earlier comparisons are unchanged.

On the workstation, two sets of 40 repeated steps per event took
76–78 ms of median thread CPU time for the blast at T65, about 71 ms
for the final support break at T67, and 9–10 ms for the first rigid
hit and the first buckle. WebAssembly without drawing used 9.32 ms
median and 17.97 ms at the 95th percentile. Elapsed times on the
shared workstation were 11.00 and 57.88 ms respectively. The support
breaks exceed a 60 Hz frame budget. Device timing remains deferred.
