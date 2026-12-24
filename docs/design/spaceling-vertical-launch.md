# First vertical flight

Run the open-sky course in Spaceling Lab. The demonstration uses the
ordinary 60 Hz walk, jump, grip, fastening and valve inputs. **J / RB**
or any pilot input takes over at the current pose. **R** restarts.

```sh
cargo run --locked --profile ci -p engine-client -- --scenario spaceling-launch
```

## Working the pad

1. Face the stop on the right and hold **I / pad Y** for one second.
   Release between jobs. Jump left over the vent with **Space / pad A**,
   turn right and peg the loading table the same way.
2. Grip the board with **S / Down**, ease right until it meets the stop,
   then release with another tap. Let it settle. Hold the tool to clamp
   the motor's flat end to the board. The clamp keeps the achieved offset.
3. For an optional proof, use the tool again to pin the overhang to the
   table. Back away at least 2 m, stand still and hold **X / pad B** for
   half a second. Come back and pull the proof pin with the tool.
4. Stand clear again and hold **X / pad B** through burnout. This button
   operates the valve in this course. Releasing it in flight cuts the burn.

## What flies

The course starts with the recovered jet seated upright and an already
sawn floorboard on the table. A test compares the staged board's dimensions,
mass and inertia with a real cut from the Lab's Spliced Roof mill. The
11.25 kg board and 37.5 kg casing fly together. The two pegged guides and
the pilot stay on the bank.

The casing rests on two 1 cm lips above a trench. A 22 cm throat opens
into a wider shaft. The clamp needs contact across the motor nose. The
pilot, lips and guide pegs can use different colliders on the same rigid
support. Readiness checks motion relative to that support and uses the
pin axes for local upright. Every pulse checks the full 1.5 m exhaust
path along the actual nozzle. The host clears casing forces after each
Rapier step, including the last pulse.

At 1.8 kN against 18 m/s² gravity the initial thrust-to-weight ratio is
2.05. The full burn reaches about 19.4 m above the pad. Spending half the
charge in the restrained proof leaves about 4.85 m of climb. The camera
follows the casing through coast and descent. An eccentric load can pitch
the nozzle into the guides and close the valve. In free flight, moving
the same load to the opposite end reverses the spin.

```sh
cargo test --locked --profile ci -p engine-rapier --lib spaceling::joinery::launch
cargo test --locked --profile ci -p scenario-spaceling-lab --lib launch::
```
