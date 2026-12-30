# Spacewars Planetary Start (`Settings → Start: Planetary` / `spacewars-planetary`)

Opt-in match start mode that brings the canonical **Field Foundry** and
**Tier-2 Crewed Heavy Launch** progression straight into live multi-planet
Spacewars matches—complete with orbiting planets, seeded atmospheres and drag,
seeded lakes, garrisons, flags, bases, loose dirt, and full ship-to-ship
combat.

Default **`Settings → Start: Ships`** preserves existing Spacewars matches
unchanged.

## How it works

When **Planetary** start is selected (either via **Spacewars → Settings →
Start: Planetary** or the **`--scenario spacewars-planetary`** shortcut):

1. **Per-seat orbiting homeworld sites (zero pre-placed ships):** Every active
   seat (2-seat 3-planet and 4-seat 5-planet rosters) begins stranded on foot
   on its own distinct orbiting homeworld atop an unbolted **Field Foundry**
   hearth beside unbolted rail sills, an unliftable `265 kg` crawler sled +
   dry heavy booster, and a dry natural golden **`ORE`** (`MaterialId(2)`)
   quarry bank clear of seeded lakes. **No starship exists in orbit at match
   start** (`ship.dead = true, ship.fragmented = true`), and surface ship
   recovery stays locked until the seat completes its first scratch-built
   launch so nobody can bypass spaceflight by standing still on their
   homeworld.
2. **Full in-situ fabrication & scratch-built Starship Core:** Using the exact
   same physical rules as [Field Foundry](spacewars-foundry.md), each
   spaceling anchors its foundry and rail sills into solid planetary bedrock,
   quarries seven `75.0 kg` golden `ORE` boulders (`525 kg` of planet), smelts
   the front crib pier, rear crib pier, `3.10 m` alloy truss deck, and dry
   `45.0 kg` heavy propellant tank, erects and bolts the gantry, excavates the
   `2.2 m+` exhaust blast trench, rolls and locks the crawler sled, clamps the
   tank, presses `150 kg` of ore propellant, then smelts and airlifts a real
   `45.0 kg` **Starship Core** (`FoundryRecipe::StarshipCore`, `0.44 × 0.44 m`
   symmetric alloy capsule in seat colors) and bolts it atop the fueled heavy
   tank (`HeavyLaunchPad::payload`).
3. **Atmospheric ascent & vacuum stage separation:** Strapped directly into
   the bolted Starship Core (`625.7 kg` wet 3-stage stack, `14.4 kN` gimbaled
   thrust), the pilot ignites straight off the pad, pitches through real
   atmospheric drag and planetary gravity, and climbs clear of the atmosphere
   (`deploy_altitude = max(atmo_height + 16 m, 40 m)`). Once vacuum clearance
   is confirmed (`[6/6] SPACE CLEAR · Press X / B`), pressing `X / B` releases
   the stage-separation clamp, imparts a real `-2.5 m/s` separation impulse to
   the spent `HeavyBooster + HeavyTank` lower stage (which drifts physically
   behind), and commissions a live armed Spacewars starship (`ShipForm::Ship`)
   at exact flight heading and momentum.
4. **Seamless bot handoff:** Any bot-controlled seat runs `FoundryLauncher`
   (`IsruRescueLauncher` → `RendezvousLauncher` → `CrewLauncher`) while on
   foot and hands straight off to its configured `MissionBot` (`RuleBot`,
   `ValueBot`, `RecoveryBot`, or `LearnedFlightBot`) on the exact tick it
   commissions its scratch-built starship in space—and handing a human seat to
   a bot mid-match resumes `FoundryLauncher` cleanly from whatever stage the
   site is in.

## Multi-site & orbiting-planet engineering

Bringing surface heavy-launch hardware onto moving, orbiting Spacewars match
worlds uncovered and resolved several genuine physical and numerical issues
without weakening game rules:

- **Per-seat entity allocation (`LaunchSiteIds`):** `SurfaceTerrain` holds
  `heavy_launches: Vec<HeavyLaunch>` with deterministic per-seat `PhysicsId`
  ranges (`44_000 + seat * 100`), letting up to 4 seats quarry, smelt, bolt,
  launch, and board simultaneously on independent orbiting planets.
- **Orbiting-frame initialization:** Every surface body (sills, hearth,
  piers, truss deck, sled, booster, tank, ore boulders, and pilots) spawns at
  its planet's live orbital + rotational point velocity with zero artificial
  world-space linear damping so moving planets never drag bolted or resting
  hardware backward across the rails. High-speed world-space orbital motion
  disables per-body Rapier CCD on surface hardware and pilots so `3 cm` sled
  runners do not trigger false CCD clamps.
- **Removable sled transit chock:** Low-friction (`0.10`) crawler sleds start
  pinned to `right_sill` by a real `HULL` transit chock so rival-planet tidal
  gravity cannot roll an unguarded `265 kg` sled off the rails during
  multi-minute smelting; gripping the sled handle releases the chock cleanly.
- **CCD-substep weld invariance (`PhysicsWorld::set_weld_softness`):** Multi-
  planet matches step `KinematicPositionBased` planets at `1000–3500 m` world
  coordinates with `max_ccd_substeps = 4`. During tiny CCD remainder substeps
  (`dt_sub ~ 0.0002 s`), Rapier's default `1e6 Hz` fixed-joint Baumgarte term
  amplified sub-millimeter `f32` endpoint quantization into violent velocity
  kicks across bolted gantries. Planetary Start opts into
  `set_weld_softness(2000.0, 100.0)` (`ω / 2ζ ≈ 63 s⁻¹`, `cfm_coeff ≈ 1.2e-5`
  at `60 Hz`), keeping bolted sills and gantries calm across arbitrary CCD
  substeps while leaving all default/single-planet welds bit-exact.
- **In-flight nozzle clearance (`Thruster::nozzle_clear`):** Ignition on the
  pad (`HeavyLaunchPad::ready` and `ignite`) still requires the full `2.0 m`
  `exhaust_clear` vent trench. Once airborne (`CrewedFlight::fire`), the live
  valve checks `nozzle_clear` (`<= 0.12 m` behind the bell) so a choked or
  grounded nozzle still cuts thrust immediately without Coriolis or tidal
  drift grazing the open-throat sled runners at `0.17–1.7 m` altitude.
- **3-stage payload structural stack (`PayloadStage`):** `HeavyLaunchPad`
  supports an optional upper-stage `PayloadStage` bolted atop `HeavyTank`
  (`HULL` clamp), gating `harness_fit`, `ready`, and `CrewedFlight::fire` so
  a pilot cannot strap onto the raw tank or ignite before clamping their
  forged `StarshipCore`, and cutting thrust immediately if the stage clamp
  releases. All standalone trials leave `payload: None` unchanged.
- **Horizon-up surface camera:** While on foot, driving a surface tank, or
  climbing under booster power, the camera aligns to local radial gravity-up
  so controls stay screen-aligned around rotating planets, then smoothly eases
  back to galactic north-up once space clears (`scratch_deploy_ready`) so
  stage separation into starship flight never twists the view, while the
  minimap stays north-up with a rotated viewport box.
- **Competitive surface-to-orbit loop (field repair, base smelting & 2×
  rebuild):**
  - *Field repair & re-forging under fire:* In live combat Planetary Start,
    orbital strikes that crater bedrock beneath a Field Foundry hearth, rail
    sill, or gantry pier break those structural `HULL` connections honestly
    (disarming ignition), and both human pilots and `FoundryLauncher` bots can
    re-anchor over surviving bedrock and re-smelt parts blasted off the pad
    (`> 18 m` away, including `StarshipCore`) from the planet's ore vein
    rather than halting permanently.
  - *Persistent base mineral smelting (`FoundryRecipe::MineralIngot`):* Once
    spaceflight is achieved, an anchored Field Foundry on a planet with a live
    friendly operational Base refines each `75 kg` mined golden `ORE` boulder
    into `+25` real base mineral units (`50%` of a defending tank's mineral
    cost) while preserving exact base ledger accounting
    (`amount + spent == credited`).
  - *Pre-launch recovery gate & post-launch `2×` rebuild:* `SurfaceRecovery`
    stays locked until a seat completes its first scratch-built launch (or
    settles after a crashed first launch attempt, preventing human soft-lock).
    Once in space, rebuilding a lost starship on an owned planet with a
    surviving anchored Field Foundry runs at twice normal speed (`4 s` vs.
    `8 s`); cratering the foundry drops rebuild speed back to `8 s` until
    re-anchored.
  - *Surface defense & raid resilience (`FoundryCanopy` & `DefenseTurret`):*
    When an opposing seat reaches orbit first—or proactively via manual mold
    cycling (`Y / T` while standing beside an anchored hearth)—an engineer can
    forge two `72 kg` defensive structures from `75 kg` mined golden `ORE`
    boulders:
    - **`FoundryRecipe::FoundryCanopy` (`140 HP`):** A `2.20 m × 0.22 m`
      solid alloy blast roof structurally bolted onto twin steel A-frame
      stanchions `3.90 m` above `FieldFoundry` (`3.79 m` clear headroom so
      tall `Carry::over_ledge` hops pass freely underneath). Physically stops
      incoming ship lasers and cannon shells above the hearth, sparks under
      fire, shatters into real `DebrisKind::Fragment` shards at `0 HP`, and
      can be re-forged.
    - **`FoundryRecipe::DefenseTurret` (`100 HP`):** A `0.56 m × 0.44 m`
      carriable anti-air cannon pod cast loose onto the hearth. The pilot
      carries it onto surviving planetary bedrock (`-6.92 m` autonomously on
      the intact rock apron left of the foundry, or anywhere on solid rock
      manually) and drives a structural `HULL` anchor (`J / RB`, `1.0 s`).
      Once anchored, it tracks raiding hostile ships within `130 m` above the
      local horizon with 1st-order lead + gravity compensation, verifies an
      unobstructed sky corridor (never shooting planet rock, own canopy,
      friendly pilot, pad, or friendly craft), and fires real Spacewars
      ground-cannon rounds (`cannon::ROUND_RADIUS`, `cannon::ROUND_MASS`,
      `cannon::BLAST`) with real recoil. Cratering its bedrock footing
      releases its `HULL` pin via canonical terrain release and immediately
      disarms the turret.
    - *Reactive autonomous fortification:* When `rival_in_orbit` becomes true
      while a bot seat is still building on the surface, `FoundryLauncher`
      reactively forges `FoundryCanopy`, deploys and bolts `DefenseTurret`,
      and then resumes building and launching its scratch starship.
  - *Autonomous orbital raids & anti-air turret keep-out (`MissionGoal::Raid`):*
    - *Read-only mission sensors (`MissionObservationV1::launch_sites`):*
      In Planetary Start matches, `MissionObservationV1` exposes each live
      launch complex (`MissionLaunchSite` and `MissionDefenseTarget`) with
      honest first-solid `cast_ray` sight lines to `DefenseTurret`,
      `FoundryCanopy`, and `FieldFoundry` within `260 m`. Standard
      `Start: Ships` matches and labs leave `launch_sites` empty.
    - *Orbital raid tactics (`mission_raid.rs`):* Once an orbital `MissionBot`
      commissions its starship while a rival is still building on the surface
      (`pre_launch == true`), it can launch an interplanetary `MissionGoal::Raid`
      against the rival's launch complex (deferring cleanly to
      `MissionGoal::Assault` whenever a hostile defending tank covers the
      raid's firing post). On station, it prioritizes targets honestly:
      suppressing an armed `DefenseTurret` first (closing inside the `130 m`
      flak envelope for flat cannon shots while firing staggered cannon + laser
      salvos and executing tangential thruster jinks between breech reloads),
      then cracking the `140 HP` `FoundryCanopy`, then cratering the bedrock
      beneath `FieldFoundry` to stall smelting. The raid breaks off cleanly
      once the site is crippled, if anti-air turret fire strips `>= 35%` of
      starting hull (or drops hull below `40%`), if the rival reaches orbit,
      or when the sortie budget expires.
    - *Anti-air keep-out (`mission_keep_out.rs`):* Non-raiding orbital bots
      treat hostile bedrock-anchored `DefenseTurret`s as anti-air guard
      hazards (`TURRET_KEEP_OUT = 148 m`, `MissionObstacleId::Turret`),
      routing around fortified enemy launch sites and filtering out nearby
      landing sites during planet capture.
  - *Diegetic build guides, tactical minimap & raid cues:*
    - *Foundry mold blueprints & live alignment snap highlights:* For the
      viewing player's own site, an anchored `FieldFoundry` renders a live
      diegetic blueprint silhouette of the active casting mold directly above
      the crucible (`FrontPier`, `RearPier`, `TrussDeck`, `HeavyTank`,
      `StarshipCore`, overhead `FoundryCanopy` roof + stanchions,
      `DefenseTurret`, or `MineralIngot`), color-coded by live physical
      readiness (warm gold awaiting ore with hopper chevron, amber-red if
      hearth bed is obstructed, emerald-green when `75 kg` ore is staged and
      clear to smelt). A live `2.20 m` exhaust blast-trench bracket inside the
      planet rock tracks real dig depth during `[3/6]`, while pier, truss
      deck, heavy tank nose-seat, starship core clamp, and unanchored
      `DefenseTurret` bedrock guides snap to bright emerald-green (and flip
      the HUD prompt to `ALIGNED · Hold RB / J` / `BEDROCK READY · Hold RB / J`)
      the exact tick real physical bolting tolerances are satisfied.
    - *Tactical minimap & anti-air lock visuals:* Planetary Start minimaps
      display each seat's launch complex (gold-rimmed rocket-spire diamond
      while `pre_launch`, cyan canopy roof cap when armored) and the real
      `130 m` (`TURRET_RANGE`) anti-air flak ring around each armed
      `DefenseTurret` (pulsing crimson during live target lock alongside a
      segmented barrel sight sweep in-world). Standard `Start: Ships` minimaps
      stay unchanged.
    - *Race & raid HUD alerts:* Pad prompts show concise `[1/6]`–`[6/6]` stage
      titles sized for split-screen legibility, live `RIVAL IN ORBIT` /
      `UNDER ORBITAL RAID` defender alerts, orbital `Rival on surface · Raid pad`
      and warning `AA TURRET LOCK` cues when hostile flak tracks the ship,
      live atmospheric climb progress (`Ascent · h/deploy_alt m`), and
      `[6/6] SPACE CLEAR · Press X / B` when vacuum stage separation unlocks.
  - *Post-launch landed-ship field service & multi-planet forward outposts:*
    - *Landed starship field repair & Forward Foundry Kit restocking:* Any
      friendly `ShipForm::Ship` that lands within `24 m`
      (`FOUNDRY_REPAIR_RANGE`) of a friendly anchored `FieldFoundry` (homeworld
      launch pad or deployed forward outpost) on a non-hostile planet restocks
      its single onboard Forward Foundry Kit and repairs hull armor at
      `6 HP/s` standalone (`FOUNDRY_REPAIR_RATE`)—or `12 HP/s`
      (`FOUNDRY_BASE_REPAIR_RATE`) when an operational friendly `Base` on that
      planet supplies real base energy (`0.5` energy/HP via its ledger), with a
      live plasma weld-arc beam between hearth and hull and `FIELD REPAIR` HUD
      status. Cratering or unbolting the foundry cuts repair immediately.
    - *Multi-planet Forward Field Foundry Outposts (`ForwardOutpost`):*
      Planetary Start ensures every non-homeworld planet also carries a dry
      natural golden `ORE` (`MaterialId(2)`) seam clear of seeded lakes. After
      reaching orbit (`boarded_once`), a pilot who claims another planet and
      disembarks within `16 m` (`OUTPOST_SHIP_RANGE`) of a landed starship
      carrying a Forward Foundry Kit can hold `J / RB` for `1.5 s` over dry
      solid bedrock clear of bases and water to unpack and bolt a forward
      `FieldFoundry` (`ForwardOutpost`, up to `8` across a match, `1` per
      planet per side). The pilot can then quarry local `75 kg` golden `ORE`
      boulders to smelt a forward `130 m` anti-air `DefenseTurret`, overhead
      `140 HP` `FoundryCanopy`, or `+25` `MineralIngot` base minerals—while
      immediately unlocking `2×` (`4 s`) ship rebuilds, forward hull repairs,
      cyan-rimmed forward outpost minimap icons, and real anti-air flak cover
      on the expanded world.
    - *Orbital field-repair retreats (`MissionGoal::Repair`) & outpost raids:*
      When a Planetary Start orbital bot drops below `48%` hull (e.g., after
      surviving flak during an orbital raid), `MissionGoal::Repair` routes it
      back to a friendly anchored `FieldFoundry` (preferring one covered by a
      friendly armed `DefenseTurret`), lands within `24 m`, holds steady until
      hull recovers to `>= 92%`, and resumes the match. Hostile fortified
      forward outposts also publish into `MissionObservationV1::launch_sites`
      (`forward_outpost: true`), so rival bots respect their `148 m` flak
      keep-out zones and can mount `MissionGoal::Raid` strikes to suppress
      them. Standard `Start: Ships` matches remain completely untouched.
    - *Autonomous AI forward outpost colonization, strongholds & base economy (`MissionGoal::Colonize`):*
      In Planetary Start, `MissionObservationV1::outpost_opportunities`
      advertises claimed, uncontested non-homeworld planets with live dry
      golden `ORE` seams (when the ship carries a Forward Foundry Kit),
      existing friendly forward outposts whose hearth is unbolted or whose
      `DefenseTurret` is missing/unanchored (`needs_service: true`, no kit
      required), or fortified friendly forward outposts that can be hardened
      with a `140 HP` overhead `FoundryCanopy` or refine `+25` `MineralIngot`
      loads for an operational friendly `Base` stalled on a mineral shortage
      for tank production (`needs_upgrade: true`, no kit required). Healthy
      post-launch orbital bots (`>= 58%` hull, clear of hostile ships within
      `200 m`, and with no active pre-launch rival launch complex to press
      first) enter `MissionGoal::Colonize`—prioritizing `needs_service`
      repairs first, then fresh kit expansion, then `needs_upgrade` stronghold
      and mineral logistics—fly to the scouted dry bedrock landing spot, touch
      down gently, settle (`TransferResult::Ready`), and disembark into
      `ForwardOutpostBuilder::for_colonization`. Using only ordinary surface,
      grip, tool, mining, recipe-cycle, and boarding controls, the bot unpacks
      and bolts the forward `FieldFoundry`, quarries surface golden `ORE`
      across the seam bench without undermining anchored footings, smelts and
      bolts a `130 m` anti-air `DefenseTurret`, hardens the hearth with a
      `140 HP` overhead `FoundryCanopy` (`SmeltCanopy`), refines up to two
      `+25` `MineralIngot` batches (`+50` minerals = one defending tank,
      `SmeltMinerals`) whenever the planet's operational `Base` is waiting on
      minerals, walks back (`BoardShip`), re-boards its starship, and lifts
      back into orbit (displaying live `Outpost · <Stage>` status in the bot
      HUD, concise capability badges like `Stronghold · 2x · Flak · Canopy ·
      Base 12%/s · Kit` when landed or on foot beside an anchored foundry,
      stronghold core glints and amber mineral-demand pips on the minimap, and
      aborting cleanly back to the cockpit if threatened or if the planet is
      lost). Standard `Start: Ships` matches emit zero `outpost_opportunities`
      and never activate `MissionGoal::Colonize`.
    - *Strategic bot doctrines (`PlanetaryDoctrine`: `Rusher`, `Balanced`, `Fortifier`):*
      Orthogonal to controller capability generations (`SpacewarsController`),
      each Planetary Start bot runs under a shared surface-and-orbit doctrine
      used by both `FoundryLauncher` and `MissionBot` (defaulting to `Balanced`
      in 1v1 matches, and deterministically mixing all three doctrines across
      3- and 4-seat matches via `PlanetaryDoctrine::for_multi_seat` without
      stacking two `Fortifier`s on the same 2v2 team):
      - **`Rusher`:** Skips all homeworld defenses on the surface to win the
        race to space; in orbit, presses homeworld raids aggressively—even
        diving into armed `130 m` anti-air flak down to `50%` hull (`32 HP`).
      - **`Balanced` (default):** Races normally, reactively forging an
        overhead `FoundryCanopy` first (instant bolted blast cover against an
        inbound orbital raider) and a `DefenseTurret` underneath if a rival
        reaches orbit before launch staging; in orbit, hits unguarded pads
        first, breaks off flak at `65%` hull (`40 HP`), claims a closer
        unclaimed neutral planet before crossing the solar system into distant
        (`> 350 m`) armed flak, and colonizes during raid cooldowns.
      - **`Fortifier`:** Proactively bolts an early `DefenseTurret` right after
        anchoring sills and claiming bedrock (before `FrontPier`, at `-6.92 m`
        on compact worlds and `-7.95 m` clear of `TrussDeck` on flatter worlds
        `R >= 55 m`) so `130 m` live flak is already armed before rushers
        arrive, adding reactive `FoundryCanopy` cover if raided pre-staging; in
        orbit, prioritizes unclaimed neutral planets and forward strongholds
        over flak-guarded raids while still taking free unguarded strikes.

## Verified end-to-end results

Automated headless E2E tests (`planetary_start_two_seats_smelt_launch_and_board_orbiting_starships_in_live_match`,
`planetary_start_scratch_deploy_refuses_ground_or_atmosphere_and_reforges_lost_core`,
and `planetary_start_setting_and_shortcut_launch_live_match_with_foundry_bot_handoff`)
verify full autonomous smelting (all 5 recipes including `StarshipCore`),
3-stage atmospheric ascent, vacuum stage separation, spent lower-stage drift,
and `MissionBot` handoff on live 3-planet orbiting matches with seeded
atmospheres and seeded lakes:

| Seed | Seat | Planet (`R`, Atmosphere) | Deployed (tick / s) | Altitude (`deploy_alt`) | Relative speed |
|---:|---:|---|---:|---|---:|
| `42` | `1` | Planet 2 (`100.0 m`, Thin) | `16,417` (`273.6 s`) | `45.0 m` (`>= 40.0 m`) | `20.0 m/s` |
| `42` | `0` | Planet 0 (`33.0 m`, Thick) | `22,238` (`370.6 s`) | `59.8 m` (`>= 55.0 m`) | `6.2 m/s` |
| `7` | `0` | Planet 0 (`71.2 m`, Thin) | `15,291` (`254.9 s`) | `45.1 m` (`>= 40.0 m`) | `18.4 m/s` |
| `7` | `1` | Planet 2 (`78.5 m`, Thick) | `19,774` (`329.6 s`) | `60.2 m` (`>= 55.0 m`) | `16.5 m/s` |

Initialization tests also verify 3-planet seeds `[0, 1, 7, 42]` and 4-seat
5-planet rosters (`seed = 42`, `seed = 7`) start with zero pre-placed orbiting
ships, refuse premature recovery or ground/atmospheric deployment, and remain
dry and intact over 10 seconds idle.

### Full 4-seat, 5-planet all-bot matches (FFA & 2v2)

End-to-end 4-seat, 5-planet multi-bot qualification tests
(`four_seat_five_planet_ffa_planetary_start_bots_launch_raid_and_battle_cleanly`
and
`four_seat_five_planet_two_vs_two_planetary_start_bots_launch_and_cooperate_cleanly`)
run all four seats autonomously for `36,000` ticks (10 simulated minutes) with
the complete live match stack enabled—seeded atmospheres, seeded planetary
winds, seeded lakes and water cycle, climate plants, garrisons, bases, and full
combat:

| Mode | Seed | Doctrines | Seats launched | Emergent orbital activity | Terrain / physics audit |
|---|---:|---|---|---|---|
| 4-seat FFA | `42` | `[Balanced, Balanced, Rusher, Fortifier]` | `2/4` (`P3` Rusher `@ 19,656`, `P4` Fortifier `@ 25,944`; `<= 36,000` ticks) | `P4` Fortifier arms turret; `6` raids (`8` cannon shots killing `P2` on-pad), `1` capture sortie, `1` field-foundry repair | Clean (`0` issues) |
| 4-seat 2v2 | `7` | `[Balanced, Rusher, Fortifier, Balanced]` | `2/4`, both teams (`P2` Rusher `@ 18,313`, `P4` Balanced `@ 20,909`; `<= 42,000` ticks) | `P3` Fortifier arms turret + reactive canopy & fires `9` flak shots; `3` enemy-only raids (`6` cannon shots crippling `2` pads), `2` capture sorties, `2` field-foundry repairs, `1` forward outpost anchored, zero teammate targeting or friendly raids | Clean (`0` issues) |

Stress-testing all four bots simultaneously under real wind, localized moving
storms, tidal gravity, and diverse planet radii uncovered and resolved several
physical and AI edge cases:

- **Non-homeworld ore-seam terrain sync & outpost haul jetpack:**
  `ensure_planetary_ore_deposit` now calls `refresh_planet_terrain` and flushes
  Rapier's query pipeline after enriching neutral-world bedrock cells to `ORE`,
  matching homeworld vein enrichment and keeping chunk revisions, geometry, and
  colliders synchronized for `terrain_diagnostics()`; `ForwardOutpostBuilder`
  now uses `step_jetpack_hop` when climbing out of a pit toward a calved ore
  boulder and finishes smelting an already-quarried boulder while the Base
  still needs minerals.
- **Live shifted-hearth pose tracking:** `FieldFoundry::casting_geometry` and
  `FoundryLauncher` track the live hearth position whenever an unbolted or
  raid-displaced foundry settles more than `0.35 m` off its nominal `FOUNDRY_X`
  slot while remaining bit-exact on nominal pads.
- **Multi-planet staging, wind & traversal hardening:** Increased combat
  `HeavyTank` gantry cliff margin (`-1.08 m` vs. `-0.28 m` drop-off) on windy
  worlds against live wind and storms, added velocity-damped wind
  station-keeping in `ExcavateTrench` and `LockSled` wind-drift bracing in
  `crew_launcher_actions_for`, added vent-slot & vent-pit tank recovery and
  backward-grip release in `SalvageTank` / `MountCore`, fixed missing
  landing-brake guards and `HaulOre` deck-edge / unreachable-boulder filters,
  and added eliminated-seat launcher cleanup in `engine-client`.
- **2v2 simultaneous-capture reconsideration:** `MissionPilot` now immediately
  reconsiders an aboard unclaimed `Capture` approach the tick a teammate claims
  that planet first, avoiding redundant landings on allied worlds.

## Try it

```sh
# Launch directly into a live Spacewars match with Planetary Start enabled
cargo run --locked --profile ci -p engine-client -- --scenario spacewars-planetary --seed 42

# Or launch Spacewars and set Settings -> Start -> Planetary
cargo run --locked --profile ci -p engine-client -- --scenario spacewars --seed 42
```

### Controls

Uses the standard Spacewars surface-sortie and ship flight controls:

- **A / D** (left stick): walk, slide gripped hardware, gimbal-steer booster,
  fire tangential EVA RCS, or turn starship.
- **Space / A**: jump, jetpack-lift hardware, fire radial EVA RCS, or fire
  starship main thruster.
- **Down / S**: tap to grip or release ore boulders, cast piers, truss deck,
  tank, or crawler sled; unlatch crew harness in flight; brake aboard ship.
- **F (P1) / Insert (P2) / D-pad Up**: hold `3.0 s` grounded and steady on dry
  rock to plant and raise your planet flag (or lower a rival flag within
  `3.0 m`).
- **J / RB**: hold `1.0 s` grounded & steady to bolt the foundry, rail sills,
  gantry piers, truss deck, sled lock, tank clamp, fuel press, or crew harness;
  hold `1.2 s` beside an evergreen bough or fallen log to saw a `75 kg` timber
  fuel block; hold `1.5 s` beside a battlefield wreck to plasma torch-cut a
  salvage ingot, or beside the anchored foundry with a staged `75 kg` ore or
  salvage charge to smelt and cast the next hardware mold.
- **E / RT**: aim & fire mining beam (`T / Y` cycles cut width, or cycles the
  Field Foundry's active casting mold while standing beside an anchored hearth).
- **K / X**: fire heavy booster main engine when harnessed and ready.
- **X / B**: stage-separate and commission your scratch-built Spacewars
  starship once clear of the atmosphere (`[6/6] SPACE CLEAR`).
