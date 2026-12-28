# Spacewars on destructible planets

The normal `spacewars` launcher entry uses the generated three-planet material
match. Each player independently selects **human**, **legacy bot**, **planner
bot**, **mission v12**, **value v13**, **recovery v1**, or **learned flight
v1** in Settings: two humans, either human/bot arrangement, or two bots
watching the same round. The default is two humans. Choices persist through
restart and relaunch.

**Settings → Starfield** sets the brightness of the sky in player views.
Choose **Off**, **Dim**, **Normal** (the default) or **Bright**. Stars drift
opposite your direction of travel, even when you turn while coasting. Larger
stars pass faster than smaller ones, so you can judge motion in open space.
When the camera pans to include an opponent, the three depths pan together.
Stars keep their size through zooms and stay off the minimap. A rematch keeps
the same sky. A new world gets its own pattern.

**Options → Atmospheres** defaults to **On**. Look for a narrow blue glow
around a planet with thin air and a deeper amber glow around one with thick
air. An airless planet has no glow. The colors stay with the planets as
they orbit and change hands. A rematch repeats the same arrangement.

Drag slows coasting ships and shortens the range of physical rounds.
It's strongest near the surface. Folding the wings reduces the area facing
the air when flying nose-first. Laser and mining beams pass through air
unchanged. See the [flight tests](design/spacewars-atmospheres.md) for examples.
Choose **Off** to remove both drag and glow from the next match. You can
replay the same world with the same terrain and lakes either way.

**Options → Wind** defaults to **On**. Look for curved white arrows
above the surface before committing to a landing. Longer, faster arrows
mean stronger wind. Give yourself some room downwind on descent. Cannon
rounds travel farther with a tailwind and fall short into a headwind.
When you rematch, each planet keeps its wind direction and speed. Switch
**Wind** off to fly in calm air with drag. An airless planet stays calm
regardless of the setting.

**Options → Storms** defaults to **On** wherever Wind and Atmospheres
are enabled. Switch it off for steady wind. A blue-grey band marks the gusts
from orbit and on the map. It travels with the wind. You can wait for it
to pass, approach from the other side or allow for extra drift on landing.
Watch the front lift dust on dry terrain, bend grass and send waves across
a lake. Water and Plants are optional. Switching either Wind or Atmospheres
off stops storms. The game remembers your Storms setting.
A rematch repeats the [storm schedule](design/spacewars-atmospheres.md#storms-1148).

**Options → Plants (next match)** defaults to **Off**. Choose **On** and
start a match to find grass and moss on up to two planets. Look for low
green cushions along rock ledges and beside the taller grass on soil.
Moss turns teal in shade and brown as it dies. If you cut a ledge loose,
the [moss](plants.md#moss-in-material-matches-336) can keep growing on
the moving rock. You can shoot it or crush it with a tank. Claiming a
planet leaves both plants in place.

A blast can send a blade flying with its root or runner. If that piece
settles on dirt with room below, look for gold dots under it as a new
root grows. The clipping spends its own reserves and can still be shot
or crushed. A lone blade withers. [Recovery](plants.md#recovering-clippings-in-spacewars-352)
happens automatically with Plants on.

Look for a short strip of brown soil on a planet with no grass or moss.
It can soak up rain and darken just like the ground under a meadow.
Warmth and rain alone cannot start a meadow. You can [bring a seed](#collect-a-grass-seed)
and [plant it](#plant-grass). Try a ship start on world seed 7 with **Mild**,
**Atmospheres** and **Water** on, and **Wind** off. Look for a meadow on
the first planet and bare soil on the third.

**Options → Wildlife (next match)** defaults to **On**. Turn on **Water**
and fly close to a deep lake. Look for six fish with bright blue stripes
and red tails. They swim together, dive when a storm crosses the water
and come back up as it passes. Try opening a crater by the shore. The
[fish](design/water.md#lake-wildlife-1151) seek deeper water as the lake
recedes. If the lake drains completely, the school is gone for the rest of
the match. A rematch starts with the same school. Turning Water off keeps
your Wildlife preference for the next wet match.

Try splashing down near the school, then stop paddling. The nearest fish
dart away, regroup and sometimes circle back for a closer look. Watch the
spaceling’s visor turn toward them. A fast asteroid hitting the water or
a crater throwing up spray can also startle them. [Clock’s aquarium](fish-swimming.md#how-fish-respond-to-swimmers)
uses the same swimming behavior.

**Options → Climate (next match)** affects lakes even with **Plants**
off. The default **Varied** gives each planet its own climate for that
world seed. To compare the same beach across matches, pick one climate
for all planets and use Rematch. Terrain, initial lake levels, air and
starting plants stay the same.

With **Water** and **Atmospheres** on, sunlight warms each lake as the
planet turns. Watch the shoreline move as [water evaporates](design/water.md#lake-evaporation-1147).
**Arid** exposes more beach than **Humid**, which also supports growth
farther inland. **Mild** offers moderate moisture. **Frost** pauses
evaporation and plant water uptake wherever it is freezing.

Try **Humid** and look above a lake. As vapor collects, a cloud grows
and darkens. Follow it downwind to see where the
[rain](design/water.md#clouds-and-rain-1147) lands. Even the first
shower can reach dry ground. With **Wind** off the first shower stays
near the lake and later clouds drift inland. **Arid** planets need more
vapor to start a cloud. You can see showers with **Plants** off.

With **Plants** on, look for grass bending in the wind. Follow a patch
through a shower. The brown soil darkens as water soaks in. Grass roots can use that [stored moisture](design/water.md#soil-moisture-1147)
even after nearby puddles have gone. The soil lightens as it dries.

On an airless planet, the lake stays liquid and plants live on their
starting water. Turning **Atmospheres** off stops evaporation and removes
the effect of air on growth. See [planetary habitats](plants.md#planetary-habitats-1146)
for an example.

Try opening a crater between a lake and a patch of moss. If water flows
in, watch the exposed rim. Moss can spread onto the [new shoreline](plants.md#growth-on-a-new-shoreline-1149),
and nearby grass can send runners through damp soil. A plant needs a
living neighbor to spread from. Drain the lake and the patch may die
back as its stored water runs out.

A restart or rematch applies the saved choice and starts the same world
afresh. New Match picks a new seed. You can leave **Dirt physics** off
and still grow both plants.

**Settings → Start** defaults to **Ships** (the normal match). Choose
**Planetary** (or launch `--scenario spacewars-planetary`) to begin every
player stranded on foot atop an unbolted **Field Foundry** on their own
orbiting homeworld beside a natural golden **`ORE`** outcrop, with **zero
pre-placed starships in orbit**. Anchor the foundry and rail sills, quarry and
smelt the gantry piers, alloy truss deck, and heavy propellant tank, dig the
blast trench, press `150 kg` of ore propellant, smelt and bolt a `45 kg`
**Starship Core** atop the fueled rocket, ignite through real atmospheric drag,
and press `X / B` once clear of the atmosphere to separate the spent booster
stage and deploy your live armed Spacewars starship in space. Surface ship
recovery remains locked until your first launch succeeds, and your anchored
Field Foundry stays useful all match: it forges an armored overhead blast
canopy (`FoundryCanopy`) and a carriable bedrock-anchored anti-air cannon
turret (`DefenseTurret`, firing real ground-cannon rounds at raiding ships) to
protect the pad against early orbital raiders (`Y / T` beside the anchored
hearth cycles casting recipes), repairs and re-forges hardware damaged by
orbital raids, refines `75 kg` golden `ORE` boulders into `+25` base minerals
(`MineralIngot`) for an operational home base, and doubles post-launch surface
ship rebuild speed (`4 s` vs. `8 s`) while intact. Autonomous bot seats run
`FoundryLauncher` on foot (reactively fortifying when a rival reaches orbit)
and hand straight off to their configured `MissionBot` on commissioning—which
flies autonomous interplanetary orbital raids (`MissionGoal::Raid`, suppressing
anti-air turrets with evasive jinks, cracking blast canopies, and cratering
rival foundries) against stranded rivals while respecting armed hostile
turrets in transit and landing keep-out. See
the [Planetary Start design note](design/spacewars-planetary-start.md).

**Recovery bot v1** is the live candidate: Value bot v13's mission decisions
with bounded terrain recovery, precise rebuild approach and supported hatch
arrival. It uses ordinary physical rebuild offsets. It is separately selectable
for either or both players; **value v13** retains its existing recovery behavior.
The HUD and scoreboard identify the candidate as **Recovery bot v1**. Runtime
diagnostics report its mission policy and exact recovery profile independently.
See the [qualification results](terrain-recovery-p1-followup-results.md).

**Learned flight bot v1** is Recovery bot v1 with its transfer legs flown by
the learned flight stack: from the moment the mission would fly toward the
entry point above its destination until the mission's own handoff, a
navigation network chooses a heading and speed every six ticks and a motor
network flies the actuators, while the mission's other priorities (recovery,
pursuit, solar escape, leaving a tank's reach, capture) keep their native
controls and take the ship back the tick they claim it. The mission also flies
its own route while the line to that entry passes a tank's reach. The HUD
shows the stack's distance and leg time beside the mission label while it
flies; runtime diagnostics report the leg counts. See the
[mission binding results](flight-mission-binding-v1.md).

Generated planets use interpolated round surfaces shared by drawing, collisions
and mining. Material quantities remain cell based. The
[surface comparison report](rounder-planets-matches.md) records the measured
cost and gameplay changes against the previous blocks.
The [routing follow-up](mission-route-clearance.md) covers the resulting landing,
transfer and pursuit acceptance fixes, including the remaining narrow margins.

The subsequent [world-selection flow](match-worlds.md) adds New Match for a
fresh seed, Rematch for the current world, and visible seeds in the menus.
The [fresh-world survey](fresh-world-survey.md) is the current assessment before
merging: sixteen new desktop matches, selected Pi reproductions, and documented
AI follow-ups. The checkpoint results below retain the original promotion evidence.

This is the same simulation, mission policy and world profile as the material
arena, with one physics step and gravity solve. This promotion changes the
client entry point and player selection, without changing terrain, damage,
landing permissions, weapon balance or AI decisions.

## Play a round

Fly to a planet, brake and land on both rear feet. Exit at the cyan hatch and
stand still on surviving ground for three seconds to raise a flag where you
stand. An enemy flag must first be approached and lowered. Destroying or
detaching its footing removes the flag and makes the planet neutral.

Clear **opposing surface forces anywhere on the planet** before capturing it.
Live enemy pilots, occupied or empty enemy ships on the ground, and finished
enemy or government tanks on the surface block flag work. Friendly units,
unfinished tanks, wrecks and flying ships leave the claim clear. Defenders
can be moving, overturned or on the far side of the planet.
The HUD shows **Opposing surface forces** when this prevents a claim.

Opposition pauses an eligible claimant's unfinished lowering or raising stage.
It resumes from that point once opposition clears, provided the claimant keeps
valid footing, balance and flag range. Losing that eligibility still cancels
the stage. An arriving defender does not undo completed ownership. Destroying
flag footing still neutralizes the planet, and surviving defenders continue
blocking a new claim. These rules use the main planet-claim host, including its
terrain labs; Classic's spaceport and pinned outpost rules are unchanged.

![Capture blocked by a landed opponent](screenshots/spacewars/surface-opposition-blocked.png)

![The flag is raised after the opponent takes off](screenshots/spacewars/surface-opposition-cleared.png)

These are production HUD captures from a controlled match-host workflow using
ordinary transfer and takeoff controls. The
[surface-force contract and replay command](surface-expedition.md#flag-and-contest-rules)
describe continuity, retirement and future ground-unit registration.

### Collect a grass seed

With **Plants** on, watch for a golden head above the grass. Follow the
small gold seed as it falls. Walk up and face it before it takes root. When
**Grass seed** appears, tap **D-pad Down**, **S** on P1’s keyboard or
**Numpad 5** on P2’s. Your hand must be free. Loose building material within
reach takes priority.

A gold badge on the suit and **Seed** in the readout mean your pocket is
full. You can still use your hand. Board and fly away with the seed, then
step out again. Each pilot can carry one seed.

### Plant grass

Stand on exposed brown soil with your hand free. When **Plant grass**
appears, tap **D-pad Down**, **S** or **Numpad 5** again. A small gold
kernel replaces the badge. If you see **Seed kept**, try a clear spot
away from rocks, other plants and the water.

**Step aside or board your ship.** The shoot needs room above the seed.
The kernel turns green as it soaks. Three consecutive seconds of suitable
conditions let it take root. Watch for the first blades, then runners that
can spread the patch. Light, water and climate decide how long it lives.
A seed that never takes root expires after 96 seconds in the ground.

### Build a base and heal

Once your flag is up, a scaffold appears at the first clear site. You can
leave while it builds. The amber bar on the roof and the **building**
percentage show progress toward 30 seconds of steady support. The number
above the structure and **Integrity** show how much damage it can still
take. Check the base readout next to your radar if the site is occupied,
the ground gives way or the frame is still settling.

A finished base starts empty. While owned and stable it gains **1 energy
and 1 mineral per second**, even in darkness. Each store holds 100.
Walk your pilot fully inside from either ramp to heal automatically.
You recover up to **5 health per second** at **1 energy per point**. If
energy runs out, stay inside to use the next charge. Walk out either way
to stop. Enemy pilots cannot enter. If service stops while you are inside,
you can still leave.

A neutral base keeps its progress, damage and stores. Reclaim the planet
to resume work once the frame settles. Capturing a rival's planet gives
you its surviving base as it stands. Destruction loses both stores. A
replacement needs an owner, a clear site and the full build time.
See [physical bases](spacewars-terrain.md#physical-bases-in-the-material-match)
for the rules. Classic spaceports and the old circular outpost trials
keep their own ship repair rules.

### Let your base build a tank

Each outpost maintains **one guard tank**. Once you claim the planet,
you can leave. A finished base normally takes 50 seconds to afford the
**50 minerals and 25 energy** for its first tank. If you need healing
inside, you get it first. The base pays both costs together when it has
room to start. Check the readout next to the radar for shortages and
obstructions. **M** means minerals and **E** means energy.

Watch for a bare chassis beside a ramp. After its wheels settle, assembly
takes **20 seconds** on stable ground within reach of the base. Healing
can use the remaining energy. Assembly continues on an empty battery.
The readout shows the tank number, progress, owner and armor. Work
pauses if the chassis tips, loses support or moves out of reach. It can
take damage, but it cannot drive, fire, defend the flag or take a pilot
yet.

The finished tank guards on its own. You can also [board and drive
it](tank-boarding.md). A surviving tank keeps its place even if it rolls
over, leaves home or outlives the base. If it is destroyed, the outpost
has to pay and build again.

Taking a planet transfers any surviving unfinished tank with its progress
and damage. Neutrality pauses work. Losing the base destroys unfinished
work without a refund. A finished tank stays on the side it joined
when it entered service.
See the [normal match tests and timing](spacewars-terrain.md#normal-match-tank-production-233).

### Drive your tank

Leave the guard to defend the planet or take it for a drive. Land and
get out with **B** on your pad, **X** on P1's keyboard or **Num 2** on
P2's. Walk until the prompt says **At your tank's hatch**. The same
button boards it. If the tank is moving, wait at the hatch while it
brakes. Release your controls after each transfer.

Right drives forward and left reverses. Let go to coast. Use the right
stick or P1's arrows to pan left or right and adjust power up or down.
You can also hold cruise (**RB**, **J** or **PageDown**) and use the
steering controls to pan, thrust to add power and brake to reduce it.
Reversing leaves your aim alone. Either ship fire button shoots.

To see a hit throw dirt out of the crater, open Scenario Settings
and change **Dirt physics (trial)** from **Off** to **Round grains**
or **Angular grains**. With the default Off setting, shots can still
cut the ground.

Release cruise, brake to a stop and press the transfer button to get
out. The guard now defends that spot. Walk or jump back to your ship
and look for **At your hatch** before boarding. Your parked ship can
still take damage. See [tank controls and survival](tank-boarding.md#player-rule)
for blocked hatches and vehicle loss.

### Pilot health and ship recovery

A ship's destruction leaves its living pilot in an escape pod or on foot.
Land the pod, exit, claim ground if necessary, then stand still on an owned
planet for eight seconds to rebuild. You need no base or stored resources.
Board the replacement after it settles. A pilot can survive losing every
ship and flag. Pilot health persists through transfers and rebuilding.
Pilot death ends that player's round, even with owned planets.
Simultaneous deaths draw. **Rematch** starts the same seed with fresh
health, terrain, ownership and bot state.

The full ship is the strongest form. Both its **Hull** and the separate
**Pod hull** absorb damage without harming the pilot inside. A fresh pod has
100 hull health. Destroying it releases the same pilot at the cockpit,
preserving health, jetpack charge and physical motion.

Weapons charge each form by its material
([#330](https://github.com/aortez/space-wars/issues/330)). From 40 units off,
the laser fails a full ship in about 14 seconds, a pod in about 6 and a pilot
on foot in about 3. Rounds closing at 300 fail a still ship on the 4th or 5th
hit and a pod on the 2nd, and kill a pilot on foot on the 1st. A slower round
costs less: one closing slower than about 236 does not kill a pilot on foot.

The on-foot **Pilot** meter is a persistent 100-point health pool. On foot,
solar damage is twice the pod-hull rate and hard landings hurt more. Boarding
never repairs either health pool; rebuilding supplies a new ship without
healing the pilot. Forced ejection from a ship or a [tank](tank-boarding.md)
grants three seconds of protection. A tank releases its pilot directly on foot.
A parked pod receives no protection from a pilot elsewhere. Pod destruction,
loss of an empty vehicle and ordinary transfers leave the deadline unchanged.
The hit that destroys an occupied hull never spills into the pilot's health. See the
[durability measurements](durability-balance.md) for heat and impacts, and the
[weapons' calibration](design/material-sources.md#spacewars-bodies) for lasers
and rounds.

### Round length and scoring

**Match length** defaults to ten minutes of gameplay time. Settings offers
5, 10, or 15 minutes and Unlimited. The HUD shows the remaining time; pausing
freezes it. At expiry, the player owning more planets wins, and equal ownership
(including zero each) draws. Count current ownership, not past captures.
Pilot death on the final step takes precedence over the time-limit result.
Rematch and New Match reset the clock. This rule applies to human and bot seats
alike, including [automatically repeated matches](auto-start.md).

The **Round Complete** menu includes a session scoreboard: wins, losses and
draws for each player, with Human or the bot's name and version as labels. It also
shows the completed round number, gameplay duration, final planet ownership
and world seed. The result uses the match rules above; planet counts do not
override a pilot-death victory.

Rematch, New Match and automatic bot matches keep the same series totals.
Restarting an unfinished round awards no result. Returning to the launcher or
closing the app ends the series; scores are not saved across sessions. Player
and bot choices can therefore be changed in the launcher for a fresh series.

![Session scoreboard at 800×480](screenshots/spacewars/scoreboard-800x480.png)

The screenshot is a rendered layout fixture. Score accounting and seat labels
have headless coverage; functional workflows play short timed human and bot
matches through the public UI, including rematches, new worlds, abandoned
rounds and a fresh session. Layout and pointer checks cover 800×480, 1024×768
and 480×800.

Device validation: the application-only build was installed on
`spacewars.local` (800×480). Three real 15-second bot rounds recorded one,
two and three draws across Rematch and New Match; the first two shared seed 7
and the third used a fresh seed. The fast-update helper verified the client
and CLI against the build bundle, with no unexpected service restarts during
the check. Original settings and the running Clock were restored afterward.

![Scoreboard after three bot rounds on the Pi](screenshots/spacewars/scoreboard-device.png)

### Controls

| Action | Assigned gamepad | P1 keyboard | P2 keyboard |
| --- | --- | --- | --- |
| Turn aboard / walk or steer on foot | Left/right | A/D | Numpad 4/6 |
| Thrust / jump or get up | A | Space | Numpad 8 |
| Brake aboard / grip, release, collect or plant a seed on foot | D-pad Down | S | Numpad 5 |
| Exit / board own settled vehicle | B | X | Numpad 2 |
| Sweep wings for cruise | Hold RB | Hold J | Hold PageDown |
| Laser aboard / mining on foot | RT or LB | E | End |
| Missile | X (west face) | K | Home |
| Aim mining | Right stick | Arrow keys | Facing direction |
| Change mining cut size | Y | T | PageDown on foot |
| Jetpack lift | Hold A while airborne | Hold Space | Hold Numpad 8 |
| Pause / resume | Start | Esc | Esc |

Release controls after boarding, exiting and vehicle replacement. A held
launch/transfer input cannot immediately fire or thrust in the new state.
On foot, release jump to recharge the [shared jump and jetpack reserve](design/spacelings.md#walking-jumping-and-jetpack-charge).
Walking at full speed restores 15% per second. Standing still restores 25%.
A tipped pod can briefly lift using brake plus thrust. Holding thrust, brake
and transfer for three seconds scuttles a stranded full ship and allows
ordinary recovery.

Each physical pad retains its assigned seat; choosing a bot does not reassign
the other pad. Human controls for a bot seat are ignored. A bot's view shows
its current task. Mission bots select planets, land, walk or fly to flags and
hatches, fight and recover using the same action interface as humans. With no
other planet to take for now, a bot burns the tanks that hold one with its
laser from beyond their reach, and then claims the planet. A bot keeps its ship
out of the reach of every hostile tank but one it is attacking: it routes round
a tank's reach, lands clear of it and follows no opponent into it. A pilot
boarding a tank ends a ship pursuit. The bots recognize the pilot and the
tank as one defender. In the [two-seat tank lab](tank-boarding.md#player-bots),
a bot can also visit its own tank and return to its ship.

### The government garrison

The planet where neither player starts is held by a government tank, olive,
with a health bar above it, which the minimap marks as it marks a flag
([#232](https://github.com/aortez/space-wars/issues/232)). The tank appears in
the match's second step, before either player can reach the planet, at the
site farthest from both ships whose ground can take it. While it lives it is an
opposing surface force to both players, wherever it is on the planet, upright
or overturned, so neither can lower or raise a flag there. Either player can
take the other two planets as before. The tank fights for no player, so no
pilot can board it; [Boarding a pilot's own tank](tank-boarding.md) gives the
rules for a tank of the pilot's side.

The guard can target either player's pilots, tanks, pods and ships, including
ships in flight, within 120 m of its barrel. It fires one round at a time.
It drives only for a shot it can't take from where it stands, at an opponent
within 40 m of its barrel. It stops about 12 m from where it first settled
or after traveling about 30 m in all. It doesn't patrol or drive back. In the
[stationary armor test](design/material-sources.md#spacewars-bodies), a
fresh tank breaks up on the sixth full hit at 300 m/s or after 6.05 seconds
of continuous laser fire from 40 m.

The government never replaces its tank. Once it is destroyed, opposing
surface forces still block claims as on any other planet. Pilot death and
the time limit still decide the round. Breaking the ground under a flag
still neutralizes that planet, and leaves the tank as it was. A tank knocked off
its planet is still a tank. The planet stops counting it once it has been off
the ground for a second or 8 units from where it last touched it, and it holds
its fire while it flies loose. Pausing freezes the tank with the match, and
Rematch places it afresh, whole, at the same site.

To play a seed's match, give its seed on the command line. The launcher opens
with that world seed. Choose Space-Wars, set **Dirt physics (trial)** in its
Scenario Settings, and play:

```sh
cargo run --locked --release -p engine-client -- --seed 4
```

`--scenario spacewars` skips the launcher and plays the dirt saved in the
settings file, which is `~/.config/spacewars/settings.toml` on Linux, or
`settings.toml` in the directory that `--config-dir` names:

```toml
[material_combat]
loose_dirt = true
dirt_mode = "angular" # or "round"
```

Both players are human unless their controllers are set to bots. Seed 4's
garrison holds a planet of radius 20, so small that its tank drives to fire on
a ship landed 27 units round from it, past the planet's curve. Seed 2's holds
one of radius 68. To play the
[acceptance](surface-expedition.md#garrison-acceptance)'s sequence on seed 4
by hand:

1. With the second player, claim the planet where that player starts.
2. Land the first player's ship on the far side of the tank's planet, and leave
   it to claim on foot. The claim stays blocked, and the tank, which can't see
   you, holds its fire.
3. Board, take off and land about a fifth of the way round the planet from the
   tank. The tank drives about 7 units and fires on your ship. Take off before
   it fires again, and land on the far side once more.
4. With the second player on foot, mine away the ground under that player's
   flag. That planet goes neutral, and the tank holds its own as before.
5. Fly the second player's ship over the tank, about 50 units above it. The
   tank fires on it.
6. Destroy the tank with the first player's laser from beyond its reach.
   At 160 m the stationary test takes about 15 seconds of continuous hits.
   The round goes on and the first player can claim the tank's planet.
7. Pause, then play on, or choose Rematch, which places a fresh tank at the
   same site.

## Settings and historical comparisons

Normal Spacewars exposes match length, both player choices, renderer/raster scale, bot combat
break interval/duration, and asteroid arrival interval/strength. Breaks leave
the bot moving and vulnerable with its weapons off. The first promoted match
keeps three planets and the established health/world profile.

`spacewars-classic` retains the prior berth-based game, its world presets,
health/planet switches, legacy bot and benchmark. Its old ship/planet-based
elimination rule is distinct from the material match's pilot survival rule.
The historical visual/headless benchmark explicitly uses Classic;
`--benchmark` without a scenario also selects it. All terrain, arena, travel,
recovery and surface lab IDs remain available with their previous controllers
and rules, except their weapons: Classic and every lab fire the same material
weapons as the match. In particular, the arena lab still forces human P1/bot
P2, while its duel variant forces two bots independently of normal match
settings.

Saved settings add `spacewars.player_1_controller`, defaulting to `human` when
reading an older file. The existing `player_2_controller` and historical world
settings are preserved. Choosing two bots stores `rule-bot` for both fields.

```sh
cargo run --locked --release -p engine-client -- --scenario spacewars
cargo run --locked --release -p engine-client -- --scenario spacewars-classic --benchmark
```

## Validation and remaining work

Client contracts cover all four seat combinations, pad ownership/disconnection,
rejection of direct human actions for bot seats, paused policy updates, bot HUD
labels, same-seed restart and saved-setting migration. Host checks cover the
normal entry's pause and reset. The physical result fixture retains pilot death,
frozen state and fresh health rather than injecting a winner.

An explicit comparison runs both the normal entry and the arena for seeds
0/7/42 with quiet or Mixed three-second asteroids, up to 180 simulated seconds.
It compares state and policy observations, outcome and material/physical audits.
Unfinished rounds remain unfinished at the cap. Run with:

```sh
SPACEWARS_MATCH_ARTIFACTS=/tmp/spacewars-match \
  cargo test --locked --release -p engine-client --bin engine-client \
  normal_match_reproduces_the_arena -- --ignored
```

The rendered functional workflows exercise every seat choice, both renderers,
saved settings, pause/controls/restart, and a real two-bot seed-7 round followed
by Play Again. The historical Classic benchmark workflow remains separate.
Artifacts are stored under:

```text
/home/oldman/.codex/visualizations/2026/09/06/01a078c0-7d43-7490-9599-f9ce4705c9b8/spacewars-promotion-20260910/
```

### Checkpoint validation (2026-09-10)

Runtime checkpoint: `b856949449bce79ec6f08da3461cbe7500f1fcd0`.

- All 1,164 workspace/all-target tests passed in both optimized and unoptimized
  builds. Large unoptimized world fixtures need `RUST_MIN_STACK=16777216`; CI
  now supplies that test-thread stack size.
- All 28 rendered UI workflows passed. The final player-selection workflow
  also passed after fitting the complete controls text into the help panel;
  it verifies all four seat choices and persistence of bot/asteroid settings.
- Formatting and Clippy passed; Clippy still reports advisory warnings.
- The retained Classic navigation baseline matched all six episodes, and the
  strategy baseline matched all twelve episodes.
- All six normal/arena comparisons matched state, bot policy and outcome at
  every sampled second and terminal tick, with clean physical/material audits.
- Six fresh Pi headless runs passed their physical audits. Their finish ticks
  and termination reasons matched the previous Pi runs for the same cases.

Each material case has a 180-second simulation budget. Finished cases stop at
the real terminal event; unfinished cases remain recorded as budget exhausted.
The pairs below compare the normal client to its arena counterpart on desktop;
the Pi column uses the headless material-match runner.

| Seed | Asteroids | Desktop normal / arena | Pi headless |
| --- | --- | --- | --- |
| 0 | Off | Both unfinished at 180s | Unfinished at 180s |
| 0 | Mixed / 3s | Both unfinished at 180s | Unfinished at 180s |
| 7 | Off | Both P2 win at tick 7,896 | Finished at tick 6,768 |
| 7 | Mixed / 3s | Both unfinished at 180s | Finished at tick 9,807 |
| 42 | Off | Both unfinished at 180s | Unfinished at 180s |
| 42 | Mixed / 3s | Both P2 win at tick 8,198 | Finished at tick 4,480 |

These checks establish that the new entry point and player selection preserve
the established match behavior. They do not establish balance or reliable
completion for every seed. Desktop and Pi finish times are not identical.
The real desktop result screenshot and Play Again capture are in
`ui-finished-match/`; final settings and complete help captures are in
`final-ui-player-choices/`. Commands, exit statuses, per-second comparisons and
checksummed Pi reports are retained alongside them.

### Installed Pi image

The pinned Pi 5/HyperPixel image built successfully (6,608 tasks), was archived
before deployment, and booted `spacewars.local` on slot A (`/dev/sda2`). The
installed `/usr/bin/engine-client` hash matches the client extracted from that
archive; the kiosk service was active with zero restarts after boot.

```text
Runtime: b856949449bce79ec6f08da3461cbe7500f1fcd0
Image:   spacewars-image-b856949.ext4.gz
Image SHA256: 97abe730c9c74e3d1ade7563118f5c8f86198327d252d38bb66fa26b5d097fbf
Client SHA256: d357165912cce8f662a849165ae5be15514b2e9fc8782624be1802658a31538f
```

The build uses the artifact directory's `kas-pinned-image.json`. The image
manifest, build/deploy logs and `installed-build.json` retain the source,
archive, root partition and executable identity. The host-distro compatibility
warning remains in the successful image build log.

All four player combinations were selected through the installed launcher's
public UI controls and launched as `spacewars`. Device screenshots confirm the
independent player choices, appropriate bot HUDs, and complete controls text at
800×480. No gameplay state was injected for this check.

The live two-bot seed-42 round used Mixed asteroids every three seconds and
four-second combat breaks at the 15-second interval. At the 45.95-second wall
capture, P1 owned Planet 1 and was hunting the opponent. The 90.91-second wall
capture showed **Player 1 wins / opposing pilot lost**, P1 pilot health 100%,
P2 pilot health 0%, and 4,480 completed simulation updates (74.67 simulated
seconds). Winner and finish tick match the Pi headless case. The exact wall
time of the terminal event was not sampled. **Play Again** then restored both
pilots and ships to full health, neutral ownership and fresh bot state.

The two active-round captures reported 60.1 and 51.7 FPS, with approximately
60 updates/second. The result-screen capture reported 25.5 FPS and zero
updates/second; these sparse samples are not a performance benchmark. The
kiosk service retained zero restarts throughout the device checks.

Handoff: a fresh paused normal match, seed 42, **human P1 / bot P2**, raster at
2×, Mixed asteroids every eight seconds. Press Start to resume. Return to
Launcher → Settings to choose a bot for either player. `pi-handoff.json` and
`pi-handoff-settings.toml` record this state. The installed UI history,
`pi-settings-bots.png`, `pi-controls.png`, `pi-bots-90.png`, `pi-restarted.png`
and `pi-human-paused.png` preserve the device verification.

This does not close the [parked landing investigations](landing-investigation-guide.md)
or the retained pod-landing regression and hard-touchdown findings in
[pilot impact survival](pilot-impact-survival.md). The previous Pi display
captures also remain below 60 FPS in some views. Larger worlds, broader damaged
ground navigation and further balance/performance tuning remain follow-ups.
See the [current survey](fresh-world-survey.md) for the subsequent readiness
assessment. Merging remains deferred for review; FPS work is owned separately.
