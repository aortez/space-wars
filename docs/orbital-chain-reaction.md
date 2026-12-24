# Orbital Chain Reaction

One shell can excavate a road 16 metres below the point it hit. The
shell cuts the neck of a rock summit. The summit falls against an upper
ledge and frees a slab. The slab strikes the next ledge, which drops a
piece of its own onto the road.

This is a local Terrain Lab experiment on the rotating planet from
[Orbital Rockslide](orbital-rockslide.md). [Second Strike](orbital-second-strike.md)
tested a second shot into packed soil. Here the gun fires once, the
tank stays on the brake and the fixed cutter stays off. The summit,
ledges, pillars and road use the same rock. Only the terrain layout
and the control inputs change between runs.

## Follow the piece that reaches the road

With seed 7, pan right for 46 ticks from 5° and fire at 35.67° and
48 m/s on tick 61. The shell contacts the summit at T84. The first
change to the ground commits at T85. These are the four excavations
on the path to the road.

| Tick | Incoming object | Ground work | Cells ejected | New rigid rock |
| ---: | --- | ---: | ---: | ---: |
| 85 | Shell | 1,178.5 kJ | 25 | 18.25 t |
| 246 | Summit, 18.00 t | 22.2 kJ | 2 | 7.75 t |
| 280 | Upper shelf, 7.75 t | 23.2 kJ | 3 | 3.00 t |
| 313 | Lower shelf, 3.00 t | 16.0 kJ | 2 | 0 t |

There are five other excavations. The summit grazes the wall at T242
and hits the pillar again at T273. The upper shelf hits at T259 and
keeps moving after its child reaches the road, cutting rock again at
T315 and T325. In all, the shell ejects 25 cells and falling rock
ejects another 21. The 46 distinct sites account for 11.5 tonnes of
chips and dust. Counting intact pieces too would double count material
that goes on to break up.

## What makes a link

The trial samples the centres of the cells about to leave the planet.
It publishes them only when the release succeeds. At that point each
new rigid body gets the index of the excavation that freed it. If a
body breaks in flight or on contact, its pieces keep that index.

A landing that ejects new ground can add a link. The incoming body's
index identifies its parent, even when several rocks land in quick
succession. Repeated hits from one piece can have the same parent.
A bounce that ejects nothing adds no link. Separate gravity failures,
tool cuts and impacts from untracked bodies cannot establish ancestry.
The report therefore traces a subset of the activity on the slope.

The existing landing solver selects the strongest qualifying contact
in a tick and supplies half its estimated lost energy to the ground.
The other half goes to the incoming rock. Gravity, rotation and
collision impulses determine subsequent motion. There is no second
explosive charge.

## Change one input

On the offset ledges the hold-fire control stays intact for seven
seconds. At 35° the falling summit frees two tonnes from the lower
shelf. That piece opens two road cells. One more tick of pan changes
the angle to 35.67°. The summit strikes harder but frees only 0.75 t.
That rock reaches the road without ejecting a cell.

Keep the 35° shot and remove the lower shelf. The summit now reaches
the road itself. Its first hit delivers 741 kJ and opens 19 cells.
Two later impacts open four more. The longer chain on the two-shelf
slope does less damage to the road. Changing a shelf changes the
whole rotating body, so the trajectories can already differ slightly
before landing.

The tank retains its armor in all nine presets. These runs demonstrate
excavation and material transfer. They do not establish a crush kill.

## Play and verify

Run the native lab from the repository root.

```sh
SPACEWARS_ORBITAL_SIEGE=chain-reaction cargo run --locked --profile ci -p engine-client --bin engine-client -- --scenario spacewars-terrain --seed 7
```

The opening waits at T60. Home fires. Hold Page Down and use keypad
4 and 6 for pan or 8 and 5 for power. Release Page Down to drive.
R resets. Use `chain-reaction-offset` or `chain-reaction-single` for
the lower shelf comparison.

The offline player also has **Trace back**. Let the first demo finish,
then use it repeatedly to visit T313, T280, T246 and T85. **Slope**
and **Block** show the two sides of a landing. **Shell** shows the
initial pulse. Step with the period key. **Play from T…** gives the
tank to the player at a reviewed tick.

Run all nine inputs with the example below. Keep its output outside
the checkout.

```sh
cargo run --locked --profile ci -p scenario-spacewars --example orbital_fault -- --chain
```

The two native traces match byte for byte. All 3,780 WebAssembly
samples match the recorded fields within 0.000004 m on tank coordinates
and exactly on the other fields. Each trial conserves material. The
previous 27 examples and nine earlier comparisons retain their traces.

On the workstation, two sets of 40 timed native steps per event gave
median thread CPU times of 14.6–15.0 ms for the shell excavation and
23.1–25.1 ms for the three linked landings. Each landing exceeded the
16.7 ms frame budget in every repetition. Across the nine WebAssembly
runs without drawing, thread CPU time was 4.61 ms median and 9.71 ms
at the 95th percentile. Wall time on the shared workstation was 5.33 ms
and 18.80 ms respectively. Device timing remains deferred.
