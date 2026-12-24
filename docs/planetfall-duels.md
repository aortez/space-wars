# Planetfall Duels

Shoot the foot of a tower and drive over it. In **Spire**, the tower
can break on landing, wedge across the pit and carry the tank up the
other side. Try the same drive without the shot.

This is the **Moon** section of the [Scorched terrain trial](scorched-terrain-trial.md).
It puts two manual tanks into the moving terrain experiment from
[Planetfall](planetfall-quarry.md). Normal matches and bots are unchanged.

## Play

Open the workstation copy of `planetfall-duels.html` offline. Pick **Spire**
and **Fell the spire first**, then **Open pit**. Both replays use the
same drive input. Take over at any point by driving, aiming or firing.
Click the small view to swap the surface and orbit views.

To start the native trial on Crag, run

```sh
SPACEWARS_SCORCHED_TRIAL=moon cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario scorched-earth --seed 7
```

| Control | Action |
| --- | --- |
| **A / D** | Reverse or drive forward. Release to brake. |
| **Left / Right** | Pan across the local sky. 5° points low to the right, 90° straight up and 175° low to the left. Driving never flips the gun. |
| **Up / Down** | Increase or decrease shell speed. |
| **J** | Switch the selected tank between cannon and laser. The laser retains its charge. |
| **Space** | Fire a round or hold the beam on a cut. |
| **Tab** | Take the other seat. Release drive first. |
| **T** | Restart the site. |
| **Tab + K** in the native client | Cycle through the five sites. **V** continues to Bank. |

The offline player starts paused. **F** replays the selected opening,
**P** pauses or resumes, and **.** steps one tick. The white bar shows
frame integrity. The colored bar shows health. The two dots in the
orbit view mark the tank positions.

**2P** restarts the browser site for two people on one keyboard. P1
keeps A/D, arrows and Space, with **Q** to switch weapons. P2 drives
with **J/L**, pans with **U/O**, adjusts power with **I/K**, switches
with **H** and fires with **Enter**. Press **2P** again to go back
to switching seats. A replay always starts with one keyboard operator.

## Five openings

Each comparison starts after 90 settling ticks. Times below start with
the first input. The offline player can reproduce the input timing
exactly. In the native trial the moon keeps turning while you decide.

* **Crag.** Tap Space. The round releases 575 t on tick 8. P2 takes
  no energy from the shell or the burst. With P2 parked, pressure
  between the roof and the ground buckles the frame on tick 229
  (3.82 s) with armor intact. Start driving right on tick 3 instead
  and P2 survives the 12 s run with 96% of its frame. It is still pinned.
* **Ledge.** Nineteen laser pulses score the pin. The twentieth frees
  43.5 t. Staying put gives a peak contact reading of 3,583 kN.
  Taking P2 and driving right from tick 22 clears the corner without
  a roof hit. Both tanks survive.
* **Span.** Take P2 and drive left. The half-metre deck splits on
  tick 237. The falling pieces chip ten more cells on landing.
  Parked tanks leave it intact for a full rotation.
* **Causeway.** The metre-thick deck carries P2 across. With P1
  firing one low round first, the shell opens the deck on tick 53
  and P2 falls through. The P2 drive starts on tick 31 in both runs.
* **Spire.** A single round frees 22.5 t. Ten cells chip off on
  impact. Start P2 left on tick 171 and brake on tick 550. The fallen
  spire carries the tank to the far side, with the chassis over 5 m
  left of the centerline. Skip the shot and P2 lands in the pit.

## What moves

The moon turns at a prescribed rate about a fixed center. Crag uses
a 40.25 m radius and 0.08 rad/s. The other sites use 23.25 m and
0.14 rad/s. Surface gravity is 18 m/s². Tanks, wheels, rounds, broken
stone and dust move in the inertial frame. The local vertical sets the
barrel direction, wheel support and settling direction. The close camera
turns with the quarry and follows a tank that drives around the rim.

The load calculation from [Demolition](quarry-demolition.md) resolves
wheel weight and stone reactions along the local vertical. The browser
shows the largest incoming load on a piece as the equivalent tonnes
at surface gravity. This is separate from the force measured on the
tank frame. A beam needs two distinct bearings for a bending estimate.
Each tick can advance one worst crack and process the strongest fresh
stone collision, with each side spending its own share of the impact.
Other contacts still move the bodies. The driven moon does not recoil.

Sixteen fine packets can settle back into a solid cell. In the Crag
opening, one cell packed back into the surface by the end of the run.
The fine pool holds 384 packets. Once full, further dirt can stay coarse.
The audit includes escaped material.

## Reproduce

```sh
cargo test --locked --profile ci -p scenario-scorched-earth --lib response::tests::moon
cargo run --locked --profile ci -p scenario-scorched-earth --example moon_duel -- --trace
```

The example plays ten openings using ordinary controls. It checks
material balance every 30 ticks and prints the tank positions in metres
relative to the original quarry. The native and browser builds agreed
to the printed precision at all 240 checkpoints.

In a workstation run of the WebAssembly module under Node, the 95th
percentile ranged from 0.10 to 4.10 ms per tick across the openings.
Four of 7,200 ticks exceeded 16.67 ms. The longest took 29.92 ms.
These timings exclude drawing and audits. Pi timing remains unmeasured.

[Orbital Siege](orbital-siege.md) takes the next step with a Spacewars
ship firing into the same terrain that carries the defending tank.
