# Pine cover in Scorched Earth (#323)

**Start the playable duel with pines.** The trunks give a driver a reason
to back up, lob a shot or break a branch. A shell can also burst on your
own cover. Use `SPACEWARS_SCORCHED_TRIAL=mixed` for the same grass and
moss without pines.

## Backing down from a trunk

The first playtest kept trees optional while we investigated stuck
tanks. On seed 7 the right tank's front tire climbed the trunk and its
rear tire stayed on dirt. At 49° the controller had switched off both
motors in both directions. With [downhill drive](../scorched-earth.md#tank-driving)
the tank backed out 11 m in six seconds at full health. Torque, grip,
springs and tree placement stayed the same. A dark strip behind each
health label keeps the numbers visible against foliage.

We drove each tank separately toward the middle for ten seconds, then
reversed for six. We repeated this on fresh hills and nine seconds into
Demo. A short retreat meant less than one metre back from the reversal
point. In those cases we tried nudging forward for two, three and one
seconds in turn, each followed by six seconds in reverse. We stopped as
soon as the tank cleared a metre.

| Short retreats out of 268 drives per row | Original | With downhill drive |
| --- | ---: | ---: |
| Fresh hills | 10 | 4 |
| Fresh hills after retries | 10 | 4 |
| After nine seconds of Demo | 16 | 11 |
| After Demo and retries | 13 | 8 |

Both dirt shapes on seeds 42 and 544 account for the four remaining
fresh starts. The right tank rolled over on 42 and came to rest beyond
60° on 544. Turning back earlier helped on both. On Angular 42, reversing
at 53° cleared 12 m. Six ticks later the tank already had enough momentum
to roll over. On the damaged seed 6 hill a branch still wedged between
the wheels. A two-second nudge freed the tank on both dirt shapes.

The desktop follow-up used both dirt shapes, the original 11 seeds below,
every nineteenth seed from 12 through 981, and 42, 309, 995 and 999.
All 134 pine CPU duels ended within 114 seconds, with a median of 40.8 s.
One of the earlier runs had gone past five minutes. Nine new duels ended
with one crew never damaging the other. Cover can still decide the fight.
The measurements below, including the Pi results, describe the original
playtest before the drive change.

## Original playtest

[Play the same hill twice](../scorched-earth.md#the-pine-duel-323).
On seed 19 the first shell clears both crowns. The next two hit the
shooters’ own trees. Once the tops fall, both crews can hit the other
tank. On Angular dirt the right tank wins with 57% health after 13
shots. Without trees the left tank wins with 55% after nine.

| First round on the HyperPixel | After the win on the Picade |
| --- | --- |
| ![A round clears two intact pines with 56 root grips](../screenshots/scorched-earth/pines-hyperpixel-start.png) | ![Both crowns are broken and 52 grips remain. Orange wins with 57 health](../screenshots/scorched-earth/pines-picade-after.png) |

Both screens show the tanks, controls and gold root grips. The shot
trail stays visible above the crown. The lower strip counts wood hits,
breaks and grips even when the broken branches overlap.

## What cover buys

In 22 matched pairs the outcome changed 14 times. Each seed ran once
on each dirt shape with the client's **Learning + move** policy on both
seats. We counted the result once incoming rounds were gone, then ran
another three seconds. These are repeatable examples on 11 hills.
They do not estimate the win rate across all hills.

| Both dirt shapes combined | Grass and moss | Add pines |
| --- | ---: | ---: |
| Median seconds to result | 32.5 | 37.6 |
| Shortest to longest, seconds | 22.4–49.0 | 27.6–74.9 |
| Left wins / right wins / draws | 17 / 3 / 2 | 12 / 7 / 3 |
| Both crews damaged the opponent | 22/22 | 21/22 |
| Rounds fired | 280 | 377 |

Wood stopped 98 rounds. **26 of those bursts still damaged the opposing
tank.** On Angular seed 1 the right crew repeatedly hit the same wood
beside the left tank. The blasts eventually killed it. The left crew
never damaged the right one. All 44 duels finished with the existing AI.

There were 64 tank contacts with wood across 13 duels. None cost armor.
On seed 19 we let both tanks settle for three seconds, drove right for
ten and reversed for six. The left tank reached x = −6.77 m on plain
hills. With trees it stopped at −18.78 m, broke two joints and backed
out to −28.68 m at full health.

**Seed 6 can wedge the tank.** We repeated the same ten-second drive
and six-second reversal on all 22 fields in three conditions. Take over
both seats after nine seconds of Demo on the ordinary and pine hills.
For the third pass, take over before the first shot on the pine hills.
The median reverse distance was about 11 m in all three. On 12 of the
22 played pine fields the tank touched wood that had lost its hinge.
On seed 6 alone it failed to reverse a metre, on both dirt shapes.
Twenty seconds in reverse still left it at full health in the same
spot. Both the undamaged pine hill and the played treeless hill let it
back out. In a [desktop repeat](../screenshots/scorched-earth/pines-seed-6.png)
the front wheel sat beside the trunk and the rear wheel rode up the
slope. The green health label was hard to read against the needles.

On seed 320 the two-player controls hit a branch at 26° and the trunk
at 44° with the same 36 m/s launch. The shots broke 24 and 16 joints
respectively on both dirt shapes and both wheel tunings. We reran the
[bank cut and moving-soil tests](../scorched-earth.md#cut-the-ground-away-321)
and [falls](../scorched-earth.md#what-a-falling-pine-does-to-a-tank).
A whole uprooted pine moved the sprung tank 0.93 m at no health cost.
Resting weight caused no drain. A severe corner hit cost 0.54% on a
wheel and the direct cannon hit cost 37.7%. The retired rigid hull is
only a drop fixture.

## Work and persistence

The original grass pressure search ran out of its 512 visits while
counting contacts in the shattered crowns. On Angular seed 19 that
discarded three entire pressure checks. The grove now reserves eight
extra visits per possible wood section. The resulting 2,048 limit
covered a peak of 1,489 across the paired fights. No grass checks or
contact batches were dropped. The impact solver separately left 15
tank impacts unpriced on plain hills and 16 with trees. In each case
its budget calculation failed to converge. None involved wood.

Two ten-minute seed 19 runs checked the shared light and plant ticks,
ground-cover stores, terrain conservation and admission limits. The
bed filled all 64 slots for 140 seconds on Round dirt and never filled
them on Angular dirt. Both runs ended with 59 live and 49 dead wood
sections, all 108 bodies still present, 52 grips and 43 broken joints.
The trees had spent 36 energy on growth. Separate win and draw tests
pause, clone and replay the field, comparing the motion of every wood
body. Reset starts fresh even after visiting the other scenes.

| Peak sampled every simulation step | Angular | Round |
| --- | ---: | ---: |
| Bodies / joints | 197 / 168 | 203 / 168 |
| Contact pairs / points | 187 / 481 | 200 / 436 |
| Loose grains / terrain fragments | 80 / 0 | 86 / 0 |
| Grass contact / visibility visits | 623 / 6,642 | 588 / 5,210 |

## Reproduction

Both clients used [`f95a92df3ae6`](https://github.com/aortez/space-wars/commit/f95a92df3ae6ae1c8c562108bc04fab9eb528e70), locked dependencies
and Rust 1.100.1. The test plan fixed seeds 0–7, 19, 320 and 455,
Angular and Round dirt, stock suspension and 60 Hz steps. The two
[established pines](../scorched-earth.md#what-the-trial-owns) use the
same 7.5 m clearance and finite stores as the range. Each starts with
54 wood sections and 28 root grips. Each admits at most 96 wood bodies
and hinges, a root plate, 35 grips, 64 foliage pieces and 128 canopy
queries per second. Dead and detached pieces count. The hill allows
192 grains, 64 terrain fragments, eight rounds in flight, 64 shot
records and 65,536 grass visibility visits per step. The cannon keeps
its 30,500 kJ payload and 5 m reach. Wood and armor keep their 5,500
and 20,000 kPa strengths.

```sh
cargo test --locked --profile ci -p scenario-scorched-earth --lib -- \
  evergreen::tests ten_minutes_with_pines --include-ignored --nocapture
```

## Live comparison

The same client on each platform ran both presets on Angular seed 19
with the same settings and a fresh configuration directory. We checked
a manual shot, turned on Demo and restarted. We sampled status about
once per second, then checked pause and resume. Combat covers seconds
4–20. The last shot lands at 33 seconds on the wooded hill, so both
aftermath windows cover 38–50. The two fields have different craters
by then. Costs include those differences.

We divided the elapsed update time by the number of simulation steps
between samples. Display rates are medians of rolling windows. Repeated
runs used the order plain, pines, pines, plain. The tables average the
two results per preset. Screenshots and tracing had their own runs.

### Desktop

Both backends ran at 800 × 480 in private Xvfb displays with the Cargo
`ci` profile. FemtoVG used software GL. Frames here count submissions.
All eight runs averaged close to 60 simulation steps per second.

| Backend | Phase | Update ms, plain → pines | Submissions/s, plain → pines |
| --- | --- | ---: | ---: |
| Winit software | Combat | 0.677 → 1.548 | 61.35 → 60.55 |
| Winit software | Aftermath | 0.571 → 1.177 | 61.65 → 60.85 |
| Winit FemtoVG | Combat | 0.597 → 1.319 | 62.25 → 62.10 |
| Winit FemtoVG | Aftermath | 0.538 → 0.995 | 62.25 → 62.10 |

With pines the client peaked at 86.5 MiB resident on software and
208.4 MiB on FemtoVG. Other builds were running on the workstation.

### Pi displays

Both Pis ran the same temporary AArch64 release binary with
`engine-client/pi-kiosk-gpu`, thin LTO and four codegen units. Its
SHA-256 begins `20241a6e3653c1da`. The Pi 4 Picade displayed 1024 × 768.
The Pi 5 HyperPixel displayed 800 × 480. The GPU runs used LinuxKMS
FemtoVG for 57 seconds each. The software fallback ran one 64-second
pair per device, plain first.

Frames here count completed display flips. For each pine run we took the median
of the rolling p95 callback intervals. The last column shows that
value averaged across runs and the worst single callback interval.

| Device | Phase | Frames/s, plain → pines | Pine steps/s | Update ms, plain → pines | Pine p95 / max ms |
| --- | --- | ---: | ---: | ---: | ---: |
| Pi 4 GPU | Combat | 60.02 → 55.51 | 60.0 | 2.094 → 4.792 | 23.62 / 47.17 |
| Pi 4 GPU | Aftermath | 60.03 → 59.04 | 60.0 | 2.047 → 3.586 | 16.87 / 36.73 |
| Pi 5 GPU | Combat | 60.07 → 60.07 | 60.1 | 0.948 → 2.184 | 16.69 / 19.23 |
| Pi 5 GPU | Aftermath | 60.07 → 60.07 | 60.1 | 0.851 → 1.609 | 16.68 / 19.03 |
| Pi 4 software | Combat | 43.56 → 34.48 | 59.9 | 1.881 → 4.581 | 35.86 / 62.87 |
| Pi 4 software | Aftermath | 49.61 → 40.58 | 60.0 | 1.640 → 3.107 | 29.04 / 52.13 |
| Pi 5 software | Combat | 60.06 → 60.06 | 60.1 | 0.771 → 1.841 | 16.67 / 24.76 |
| Pi 5 software | Aftermath | 60.06 → 60.06 | 60.1 | 0.682 → 1.334 | 16.67 / 20.27 |

The Pi 4 kept up with the simulation while missing some refreshes,
especially on software. In the GPU combat runs the solver alone went
from 0.63 to 1.84 ms per step there, and from 0.29 to 0.86 ms on the
Pi 5. Across both displays, combat polls peaked at 104 → 197 bodies,
4 → 168 joints, 165 → 185 contact pairs and 278 → 480 points. Neither
field spawned a terrain fragment. Resident memory peaked at 74.3 MiB
on the Pi 4 and 74.0 MiB on the Pi 5 with GPU rendering and pines.

A separate pair of GPU runs recorded successive kernel display
completions. On the Picade, 57 of 2,567 intervals took more than one
refresh on the plain hill. With pines that rose to 314 of 2,313.
The 95th percentile went from 16.67 to 33.33 ms and the longest interval
was 50.01 ms. Samples span combat and aftermath. We only compared consecutive
completions within each trace window.
On the HyperPixel every recorded interval spanned one refresh in both
runs, 3,104 intervals without trees and 3,092 with trees. No comparison
reported a voltage alarm or a display completion read error.

Both displays also ran Round dirt. The right tank won with 61% health,
two wood hits and 43 broken joints. All ten runs per device passed the
pause and resume check. We removed the temporary builds and verified
that both kiosks had resumed Clock with their original binaries and
settings.

To repeat with the [live capture script](../../tools/match-live-capture.sh),
use direct simulation on seed 19. Set `MATCH_CAPTURE_SNAPSHOTS=0`,
`MATCH_CAPTURE_POLL_SECS=1` and `MATCH_CAPTURE_UNTRACED=1`. Run
`MATCH_CAPTURE_PRESET=scorched-mixed`
and `MATCH_CAPTURE_PRESET=scorched-pines` on the same binary with
`MATCH_CAPTURE_BACKEND=linuxkms-femtovg` or `linuxkms-software`. Repeat
the GPU pair with `MATCH_CAPTURE_UNTRACED=0` for traces. Use
`scorched-pines-round` and `MATCH_CAPTURE_SNAPSHOTS=1` for the additional
visual check. Summarize the Angular runs with the same time windows for both presets.

```sh
python3 tools/scorched-grass-summary.py --pine-pair "$PLAIN_RUN" "$PINE_RUN"
```
