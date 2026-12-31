# Clock

Clock displays the device's local `HH:MM`, with a blinking seconds colon and
12/24-hour formats. The client supplies wall-clock readings; the scenario never
reads the system clock. Configure the device's timezone/NTP as described in
[Pi kiosk](pi-kiosk.md).

Implementation checkpoint for [#19](https://github.com/aortez/space-wars/issues/19):
the useful clock, Falling and Color Cycle are merged, as are Meltdown (#52),
Duck and composed Marquee/saved text (#53), and time-change-triggered Digit Slide.
The Duck upgrade (#69) adds calibrated platform planning and generated wall-tag courses;
Rain (#79) adds variable showers and a passive floating rubber duck. Storm effects,
flashlight effects and multiple concurrent timed animations remain future work.
Player and automatic duck visits can already share one timed event's scene.
Crow (#84) adds a lightweight, independent visitor to the digit face.
Explosion (#76) scatters individual lit cells as bouncing rigid-body debris;
its reassembly (#135) brings the blocks back into the latest clock face.
Coins (#581) turns the lit cells into coins that drop and pile, a magpie
carries a few of them off, and the rest fly home by the same reassembly,
which grows back what the bird kept. The corner lamps (#621) follow what
moves with a spotlight, start at knocks, light the digits that change and go
out for a few seconds when worked too hard (#631). By day they light the plants
too, enough to keep grass after the ceiling closes, and at night they glow too
dimly for it (#634).

## Layout

The fixed four-slot digit face is centered on both screen axes. Empty leading
hour slots keep their position in 12-hour mode, so a reading change does not
recenter the clock. AM/PM remains just below the face's right edge.
The room uses [Spacewars' meters, tonnes and seconds](design/world-scale.md).
The solver's length unit is 1 m and gravity is 18 m/s². One digit block is
4 m across. The face spans 120 × 36 m on every display. The camera shows the
whole room, leaving at least 6% of the width on each side of the face and
enough height for the frame, letters and visitors.

| Display | Width (m) | Height (m) |
| --- | ---: | ---: |
| Cabinet (4:3) | 136.36 | 102.27 |
| HyperPixel (5:3) | 136.36 | 81.82 |
| Widescreen (16:9) | 136.36 | 76.70 |
| Portrait (3:5) | 136.36 | 227.27 |
| Strip (4:1) | 242.42 | 60.61 |

Compare the same duck visit on the [cabinet](screenshots/clock/meters-cabinet.png),
[in portrait](screenshots/clock/meters-portrait.png) and
[on a strip](screenshots/clock/meters-strip.png). The duck has a radius of
1.36 m in all three rooms.

The rails and hinged doors are 2.25 m thick. The floor drain opens to
6.8 m across. A soil cell is 0.426 m on a side, so the standard floor takes
320 columns of three cells each. When a resize moves the floor, soil and
residents resting on it move with it. Residents on the face stay there.
A resize that would force residents into one another or into the face
keeps the last floor they fit until there is room again.

The renderer measures strokes against a view 480 logical pixels high.
Diagnostic positions ending in `_milli` are millimeters and velocities are
millimeters per second. Fractions such as the door opening remain thousandths.

A shaded header and wooden base occupy the top and bottom **8%** of the display.
The floor was previously 16% high; its actual surface, colliders, course anchors
and water beds moved down together. The upper band is a decorative **rain canopy**, not
a solid ceiling or another water pool. Finite rain parcels start beneath its
underside, with room for their initial streak/drop extent; amount, cadence and
parcel limits are unchanged. Marquee content clips inside the two bands, while
event notices and the player label can use the top band. No new physics bodies
are needed; the canopy adds just two draw primitives.

At 1024×768 the floor is approximately 61 pixels high instead of 123, and the
digit face moves down approximately 54 pixels. Headless production-renderer
captures cover Picade, HyperPixel and portrait, both time formats, and idle,
Rain, Falling, Meltdown and Marquee:

```sh
SPACEWARS_CLOCK_ARTIFACTS=/tmp/clock-layout \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  centered_clock_and_wooden_floor
```

Tests check centered face pixels, equal band heights, wooden floor openings,
AM/PM clearance, unchanged cell sizes, rain emission below the canopy, and event
framing in both render adapters. The earlier floor-height change altered the
arena geometry, so identical seeds can have different duck/hazard encounters;
see the centered-arena checkpoint below.

Real-device captures from **sw-picade-2** (1024×768, release build):

| Centered idle face | Heavy Rain below the canopy |
| --- | --- |
| ![Centered Clock on Picade](screenshots/clock/picade-centered-clock.png) | ![Heavy Rain on Picade](screenshots/clock/picade-centered-rain.png) |

Additional fixed-reading production-renderer fixtures: [HyperPixel, 800×480](screenshots/clock/hyperpixel-centered-clock-fixture.png)
and [portrait, 480×800](screenshots/clock/portrait-centered-clock-fixture.png).
These two are headless layout captures, not deployments to additional devices.

### Wooden frame and soft lighting

Thin wooden rails surround the sides and top, joining a wooden base at the
existing walking surface. Flat floors, duck platforms and moving drain panels
share the frame's warm color, bevel and grain. The physical floor supplies the
base, so drain gaps remain open all the way through; no second decorative rail
covers them. Floor heights, colliders and duck courses retain their geometry.

A small brass lamp sits just inside each junction of the top and side rails,
lighting its upper corner; [Corner lamps](#corner-lamps-621) has how they look
and what they do. Lit digit cells, the colon
and AM/PM cast a dim halo in their current color, while inactive cells stay
subdued. The header uses a dark warm finish, and narrow shadows inside the side
and top rails give the room depth. The frame scales with the shorter display
dimension. Duck doorways are sections of the side rails: the wood, bevel and
grain lift together on a top hinge, then return flush with the wall. Both sides
swing inward and upward, revealing a darker opening and a faint moving shadow.

Cell halos follow falling bars, exploding blocks, melting/reforming cells and
marquee transformations. They fade with their source cells, and moving content
keeps its existing digit-slide and marquee clipping. The wooden frame and corner
lights remain visible throughout events, including when the normal face fades
away for a marquee.

Both render adapters use the same bounded geometry: four translucent shells per
emitting cell, plus a fixed surround and the two corner lamps. There is no blur
buffer, lighting simulation or new collider for the lighting. Classic retains
the original seven-segment geometry; additional faces are described below.

**Corner placement (2026-09-29):** The lamp centers now sit 1.3 rail widths from
the top and side edges, down from 1.8—about five pixels closer to each corner
at 800×480. Render checks passed at 800×480, 1024×768 and 480×800; pixels outside
the two corner light areas matched the previous fixtures exactly. Release
`acd5c08` was fast-deployed to `spacewars.local`, where the running client matched
the bundle and reported 60.1 FPS / UPS with zero unexpected service restarts.
Saved settings, including the selected Serif face, were preserved.
[Updated corner lights on the device](screenshots/clock/hyperpixel-corner-lights-device.png).

These are display-free captures through the production renderer and native text
overlay, not device screenshots:

| HyperPixel layout, 800×480 | Picade layout, 1024×768 |
| --- | --- |
| ![Wooden frame and lighting on HyperPixel layout](screenshots/clock/hyperpixel-framed-clock-fixture.png) | ![Wooden frame and lighting on Picade layout](screenshots/clock/picade-framed-clock-fixture.png) |

The [portrait fixture](screenshots/clock/portrait-framed-clock-fixture.png) covers
480×800. Regenerate date-visible captures with `SPACEWARS_CALENDAR_ARTIFACTS` and
the `clock_calendar_date_renders_in_band_through_native_text_overlay` test below.
These fixtures predate the lamp heads of #621; [Corner lamps](#corner-lamps-621)
has current captures.

The shared wooden material also follows the moving floor during Rain:

![Wooden drain panels during Rain, rendered fixture](screenshots/clock/hyperpixel-wooden-panels-fixture.png)

The refinement passed 275 scenario tests (four ignored) and all 63 client clock
tests, including both render adapters, portrait layouts, door motion, shared
water and floor recovery.

**Refinement device validation (2026-09-28):** Release `b2e525f` was built with
Yocto and fast-deployed to `spacewars.local`. The installed client, running
executable and CLI matched the exported bundle; the client SHA-256 begins
`dca8d69fdea8b837`. The service remained on PID 22365 with zero unexpected
restarts and reported 60.1 FPS / 60.1 UPS. All saved preferences were unchanged.
Live captures verified the unified floor and course material, lifting flap and
flush closure. Both outer 10-pixel side rails in the
[closed-entrance capture](screenshots/clock/hyperpixel-refined-door-closed.png)
match the normal clock capture exactly. Clock was left running in Demo mode
with the date visible.

| Refined clock on device | Matching course and open flap on device |
| --- | --- |
| ![Refined wooden clock on HyperPixel](screenshots/clock/hyperpixel-refined-clock-device.png) | ![Matching wooden course and open wall flap](screenshots/clock/hyperpixel-refined-door-open.png) |

**Initial device validation (2026-09-28):** Release `fc9da2e` was built with Yocto and
fast-deployed to `spacewars.local` (800×480, raster 2×). The installed client,
running executable and matching CLI hashes matched the exported bundle. The
service stayed on PID 21998 with zero unexpected restarts; a later live Duck
sample reported 60.1 FPS / 60.1 UPS. The client SHA-256 begins
`47e710a9c3b1cec0`, and the CLI SHA-256 begins `64fcae9a1decd1a0`.

Live captures verified the entrance swing, flush closure and mirrored exit,
including the exit during overlapping Rain. Both outer 10-pixel side rails in
the closed-entrance capture match the normal clock capture pixel-for-pixel.
Every existing saved preference was preserved. The newer settings format added
default Crow/Explosion switches and the controller-profile field. Clock was
left running in its original Demo mode with the date visible.

The [normal clock capture](screenshots/clock/hyperpixel-framed-clock-device.png)
and these doorway captures come from the device:

| Entrance lifted | Entrance closed flush |
| --- | --- |
| ![Hinged wall lifted on HyperPixel](screenshots/clock/hyperpixel-hinged-door-open.png) | ![Wall closed flush on HyperPixel](screenshots/clock/hyperpixel-hinged-door-closed.png) |

### Corner lamps (#621)

Each lamp is a small brass head on the junction of the rails: a mount, a hood
turned the way its light points, and a bulb with a soft bloom, so it reads as
lit at the device's scale. Around it is the corner's original glow. Below it,
behind the cells, is a softer light the lamp throws down and into the room,
seven overlapping discs along its aim that grow wider and fainter with
distance, so the light has no edge to speak of.

At rest a lamp gives 40% of its full light (#629): the glow, the bloom and the
thrown light at 40% of full, and a bulb that glows amber, without the hot core
it shows above rest. Resting lamps draw the same primitives every tick, so they
never change a frame on their own.

#### What the lamps do (#631)

Each lamp acts on what it perceives ([below](#what-the-lamps-perceive-630)):
it follows what moves with a spotlight, starts at knocks, lights the digits
that change on its side and, worked too long too bright, goes out for a few
seconds. Nothing in it names an event, visitor or resident, so a ball rolled
across the floor is followed like the duck. A lamp does one thing at a time:

- **Rest.** The steady glow above, its light falling down and inward. Now and
  then a resting lamp fidgets: two to four quick dips in brightness.
- **Notice.** A mover catches its eye. The lamp turns toward it, its light
  narrowing a little and brightening, and tracks it if its interest holds; it
  rests again if the mover dulls or leaves. A knock is not something to turn
  toward: it startles the lamps or dips their power, as below.
- **Track.** The light gathers into a spotlight that follows the mover, a
  little ahead of it. The beam lays a pool of warm light over the wall and the
  floor, and whatever small thing is drawn over the pool warms toward white in
  it: the cells, with the dark guides of unlit cells just showing, the duck, a
  coin, the spider, a bird. The mover shades what the beam warms behind it,
  away from the lamp. A mover that stops is watched for three quarters of a
  second as it settles, and then the lamp rests; one that leaves
  the view is searched for. Either way, another mover that catches the lamp's
  eye meanwhile takes the beam straight away.
- **Search.** The beam, a little wider, drifts on the way the mover went and
  sweeps three cells either side of where it was last seen. The lamp tracks
  the mover again if it moves back into view, takes up another that catches
  its eye, or rests after two seconds.
- **Present.** When the reading changes, a resting lamp may light the digits
  that changed on its side, the hours on the left and the minutes on the
  right. Its beam settles on them for about two seconds and widens back to
  rest by two and a half.
- **Out.** The bulb sputters out, stays dark for 2.5 to 5 seconds, sputters
  back on and warms up. The glow, the bloom and the thrown light go with it,
  so its corner of the room goes dark. About half of outages give off a tiny
  flash and five golden sparks as the bulb goes dark; the sparks fall inward
  at the room's pull and fade within 0.7 seconds.

A knock **startles** a lamp over whatever it is doing, and `clock state`
reports `startle` as its state for the 0.3 seconds it lasts. The knock must be
12 cells a second or more within half the room's height of the lamp's head,
or stronger in proportion farther off. Half of startles flare the bulb by 64
to 130 percent, fading; the rest are a quick flicker. A lamp startles at most
once a second.

Three drives steer a lamp:

- **Interest** follows how much the most appealing mover in view catches its
  eye: the mover's salience (its speed in cells a second times its size in
  cells, more as it starts moving) over the lamp's threshold, its appeal. The
  lamp notices a mover of appeal 1 or more once its interest reaches 1, and
  lets a noticed one go below 0.4. Interest left from a mover it followed
  makes it quick to take up the next, but only one that catches its eye on
  its own.
- **Boredom** builds while it tracks one mover. At 1 the lamp tires of it,
  rests and leaves that mover alone for 10 seconds.
- **Heat** builds while the bulb burns brighter than rest: twelve seconds at a
  full spotlight bring a cold bulb to 1. At rest it sheds nearly two thirds of
  its heat every 30 seconds, and four times as fast while out. Above 0.85 the
  bulb sputters now and then, and at 1 it goes out. So a bulb goes out of heat
  only after long bright work: following the busy movers of an event, or a
  visitor.

A knock of 30 cells a second or more dips the power to both lamps for about a
quarter of a second, at most once every 20 seconds, and takes out the hotter
bulb if its heat is 0.7 or more. Every lightning strike (#625) dips the power
the same way, without waiting out that rest, and a bolt that comes down within
9% of the room's height of a lamp's head takes that lamp out, unless the other
is out already. A bulb also goes out of nothing once in 30
to 80 minutes of rest.

The run's seed makes one lamp eager and the other lazy:

| | Lazy | Eager |
| --- | --- | --- |
| Salience that catches its eye | 6 | 3 |
| Interest closes most of its gap in | 0.35 s | 0.12 s |
| Turns toward a mover before tracking it for | 0.35 s | 0.15 s |
| Tracks one mover before tiring of it for | 6 s | 10 s |
| Aim's top speed and acceleration, in cells | 30/s, 110/s² | 45/s, 180/s² |
| Presents a change on its side, if resting | half the time | 90% of the time |
| Fidgets once in this much rest | 90 to 200 s | 45 to 120 s |

The lamps share the work. Each minds its own half of the room: a mover more
than a cell past the middle is the other lamp's while that lamp is free, and
catches this one's eye at half its salience while the other is busy. Neither
takes the mover the other holds unless that mover far outshines the rest: a
salience of 30 or more, three times the next. A tracked mover on the other
lamp's side passes to that lamp when it is free, that is resting, noticing,
searching or presenting with its bulb below 0.85, and not tired of the mover:
as the mover crosses the middle, or as the other lamp comes free while a mover
this one took up over there, at half its salience, is still there. The two
are never out together: neither goes out while the other is out. Meanwhile a
hot bulb takes on nothing new, and one that reaches full heat lets go of what
it follows and rests.

A beam's aim and width move under top speeds and accelerations, so it swings
with some weight. At rest the light settles exactly on its place, so the
resting face stays still.

| Steady | Following a ball |
| --- | --- |
| ![The 12:39 face at rest, a dim amber lamp in each upper corner](screenshots/clock/lamps-800x480-steady.png) | ![The left lamp's beam on a ball rolling along the floor, the ball lit in its pool](screenshots/clock/lamps-800x480-track.png) |

| Presenting the minutes | Outage |
| --- | --- |
| ![The right lamp's beam on the minutes, their cells brighter and their unlit guides showing in the pool](screenshots/clock/lamps-800x480-present.png) | ![The right lamp out, its corner dark, the left lamp steady](screenshots/clock/lamps-800x480-outage.png) |

![A ball rolled across the floor, followed by the left lamp and handed to the right one; the right lamp presenting the minutes; and an outage of the right lamp, every second frame at 800×480](screenshots/clock/lamps-800x480.gif)

A ball followed at [1024×768](screenshots/clock/lamps-1024x768-track.png), and
a present in the [480×800 portrait](screenshots/clock/lamps-480x800-present.png),
where the beam falls steeply onto the minutes.

**Setting.** **Lamps**, in Clock's Scenario Settings and in the live Clock
Controls, is Lively by default. Steady keeps both lamps at rest whatever goes
on, and an outage under way skips to its warm-up. Lively lamps act under every
event profile, Off included, where they follow a player's duck. The setting is
saved with the others. In both it is on the Look page, between Theme and
Afterglow. Left and Right switch it.

| Pause menu | Scenario Settings | Portrait |
| --- | --- | --- |
| ![Lamps Lively, selected, between Theme and Fonts on the Look page of the pause menu's Settings, with what it does under the rows](screenshots/clock/lamps-800x480-live-controls.png) | ![Lamps Lively, selected, between Theme and Fonts on the Look page of the launcher's Clock settings](screenshots/clock/lamps-800x480-launcher-controls.png) | ![The Look page in the 480×800 view](screenshots/clock/lamps-480x800-live-controls.png) |

**Isolation.** The lamps draw from a seeded stream of their own, never the
event schedule's, and only read the scene, so they never change it: the same
seed runs the same events, visits and arena accounting at the same ticks, with
every body where it would be, whether the lamps are Lively or Steady, and the
same seed gives the same lamps.

**In a run.** Over an hour of Demo with the reading moving on every second, at
seeds 42, 7 and 1234, events filled 58 to 61 percent of the hour, and a lamp
tracked something through 7 to 10 percent of event time. Each lamp rested 88
to 94 percent of the hour. In each hour the lamps noticed 110 to 165 movers,
began 275 to 381 tracks of about 1.2 seconds (a handoff or a change of mover
begins a new one), handed 10 to 22 movers over, startled 18 to 26 times,
presented 30 to 47 changes, fidgeted 53 to 63 times and dipped 2 to 6 times.
Bulbs went out 6 to 10 times an hour. All but two of the 23 outages came of
heat, every one of those to the eager lamp, after 9.6 to 18 seconds of
tracking in the minute before; 11 of them came during events. Between events
the lamps follow the duck and the spider. The right lamp presents most, since
the minutes change every minute and the hours once an hour.

**Drawing.** Both render adapters take the same bounded geometry. The head is
a hood polygon and up to three discs (mount, glass and, above rest, the core);
the bloom, the glow and the thrown light are translucent discs; a narrowed
beam is six nested fans clipped to the view and its pool eight discs. The
beam, the pool and the thrown light sit behind the cells and over the floor,
like the ceiling's sunlight. Whatever small thing the scene drew over the
pool, a cell, a label, a dark guide, the duck, a coin, the spider, a bird or
a fixture ball, as a polygon, disc or line, takes the pool's light in place:
its colors move toward warm white by as much as the light at its middle
gives. The mover the lamp follows shades what lies behind it as the lamp sees
it, taking nearly half the light just past its edge and none from about its
own length behind its middle, but it never shades itself. A thing that
reaches more than about a third of the pool's radius from its middle takes
less of the light, and one that reaches past half of it, like Meltdown's
water, stays as the scene drew it, so nothing snaps into or out of the light
as it grows. The light reads whatever the scene drew, so it follows any face,
keeps each thing in its place in the drawing order and adds nothing to the
frame. The resting lamps are 50 primitives, 22 more than the lamps before
#621 (564 for the whole 23:58 face with the date at 800×480). A present adds
15 more at 800×480, 1024×768 and 480×800, and a beam on a ball on the floor 9.

**On the cabinets.** On 2026-11-13 a Raspberry Pi 4 cabinet, sw-picade-2 at
1024×768 over HDMI and drawing through the GPU scene, ran this code from
`/tmp` with events Off, once with Lively lamps and once with Steady ones. Each
pass sampled the idle face and then the duck, the spider and coins twice,
every two seconds. Every sample of both passes held 60 frames a second, and
the display flipped 60 pages a second in every window. In the 27 samples taken
while a beam was narrowed onto a mover, the frame's work on the CPU took a
median 0.94 ms, at most 3.1 ms, against 0.81 ms at the same points with Steady
lamps, and drawing the scene 0.32 ms against 0.26 ms. The two passes showed
different minutes, and the idle faces put 0.06 ms of the first difference and
0.02 ms of the second down to the face itself. The headless benchmark,
`benchmark-clock.sh` with the CPU raster at scale 1 and three 40-second runs a
case, took 7.2, 7.5 and 7.5 ms a frame for the idle face, the duck and the
spider at 1024×768, and 4.4, 4.6 and 4.8 ms at 800×480, at worst 9.6 ms at the
95th percentile. A beam is narrowed for about a tenth of the duck's frames and
13 to 29% of the spider's in those runs. No HyperPixel was measured live, so
800×480 has only the headless numbers. The build measured also drew four discs
of shadow behind a followed mover, which this code leaves out.

**Diagnostics.** `clock state --json` carries a `lamps` block. For `left` and
`right` it gives the lamp's `temperament` (`eager` or `lazy`); its `state`
(`rest`, `notice`, `track`, `search`, `startle`, `out` or `present`) and
`state_ticks`; its `target`, the mover it notices, tracks or searches for, by
`world`, `entity` and `role` as perception names it, or `null`; `aim_milli`,
where its light points in thousandths of a view unit; `narrow_milli`, 0 at
rest and 1000 for a full spotlight; `brightness_milli`, 400 at rest and 1150
in a full spotlight; and its `drives`, `interest_milli`, `boredom_milli` and
`heat_milli`, each acting at 1000. The block then counts the run's `notices`,
`tracks`, `handoffs`, `startles`, `outages`, `presents`, `fidgets` and
`dips`, and carries what the lamps perceive in `perceived`. These replace
#621's mood fields, so the state's schema is 25. `spacewars-cli clock state`
prints a `Lamps:` line with the setting and the counts; a line for each lamp
with its temperament, state, target as `world:entity/role` and ticks in it,
its aim, width and brightness, and its drives; and the `Lamps perceive:`
line.

Fixtures and captures start an outage, a startle, a present of the digits on
a lamp's side, or rest with `ClockState::preview_lamp`, as an event preview
does. Lively lamps carry it on; Steady ones calm it at the next step. A fixture ball rolled along the floor, from
`ClockState::rolling_arena_ball`, gives the lamps something to follow.

**Tests.** `lamps_tests` roll a fixture ball across the floor at two seeds,
one with each temperament on the left. The lamp on the ball's side follows
it within 0.75 seconds, its beam within 8 degrees of the ball as seen from
the lamp's head once it has followed it for half a second; the ball passes to
the other lamp at the middle; and both rest within 3 seconds of its leaving
the room, or within 2 seconds of its stopping. Three minutes of Demo at seed
12 give the same lamps for the same seed, keep Steady lamps at rest, and run
the same events, visits, arena accounting and bodies, each where it would be,
every tick with Lively lamps as with Steady ones; the lamps are never both
out, and a bulb goes out of heat during an event after at least 10 seconds of
tracking in the minute before, as this run has it. Resting lamps draw the same frame for ten seconds, and an outage
darkens only its lamp and ends on the same rest. At three aspect ratios a
present lights the cells in its pool, a ball rolled in from the right is
followed by one lamp and then the other, every beam stays in view, the light
only warms things in its pools, each in its place and as opaque as it was,
and the lamps come back to the very same rest. A ball the left lamp follows
is lit. The `lamps`
state shows each lamp's activity, target and drives, and an older state reads
as resting lamps. The ignored `what_an_hour_of_demo_looks_like` reports the
hour above.

The tests in `lamps::brain` feed the lamps percepts by hand: a lamp notices a
mover on its side, follows it closely, holds it in its light only while it
notices or tracks it, and rests after losing it; the eager
lamp notices what the lazy one lets pass; a lamp takes up only movers that
catch its eye on their own, whatever interest it has left; a lamp tires of a
mover and notices it again ten seconds later; a mover crossing the middle
passes between the lamps, unless the other lamp is tired of it; the lamps
share only a mover that far outshines the rest; a hot bulb goes out, and
never both; sparks fly from the tick a bulb goes dark, in one burst, and stop
when it is calmed; a big knock dips the power at most once in 20 seconds;
every lightning strike dips it, and one near a lamp takes that lamp out, never
both; a knock near a lamp startles it, at most once a second; a lamp presents the
digits that changed on its side; a resting lamp is exactly steady but for its
fidgets; the beam moves under its limits and stops at the room's edge for a
mover that runs out; Steady lamps rest; and the brain is seeded. The tests in
`render::lamp` pin the light a steady scene's lamps give off at 40% of full,
with full light as #621 drew it; the amber glass at rest; the hot core fading
in above rest; a pool warming the small things drawn over it in place,
whatever their shape, and leaving larger things, what lies under the pool and
text as they are; the shadow of the mover a lamp follows, which shades what is
behind the mover but not the mover; and a thing growing in a pool, which fades
out of its light without a snap.

The capture test draws the steady lamps, a ball the left lamp follows and
hands to the right one, the right lamp presenting the minutes, and an outage
with sparks at 800×480, 1024×768 and 480×800, through the production raster
adapter, and checks each frame's export through the vector one for
non-finite values. It checks that each ends on exactly the steady face and
that the ball is handed over, and draws the Lamps control on both pages.
Given a directory, it writes the stills, the controls and every second frame
of the 800×480 film:

```sh
SPACEWARS_LAMPS_ARTIFACTS=/tmp/clock-lamps \
  cargo +1.89.0 test --locked --profile ci -p engine-client --bin engine-client ui_render_tests::lamps
cd /tmp/clock-lamps/film
ffmpeg -framerate 30 -i frame-%04d.png -vf "scale=600:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=96:stats_mode=full[p];[b][p]paletteuse=dither=none" -loop 0 ../lamps-800x480.gif
```

#### What the lamps perceive (#630)

Each tick, before they act, the lamps look at the scene, and what they see is
all they act on. Their perception names no event, visitor or resident, so
whatever is a body is seen, including things added later. The lamps share one
perception: what one lamp would see differs from the other's only by where it
stands, which each lamp weighs from its own position. They perceive:

- **Movers.** The six most salient bodies moving at a cell a second or more
  with any part in view. Salience is a body's speed in cells a second times
  its size in cells (half the longer side of its solid bounds), twice that as
  it starts moving, 37% more two seconds on, and fading from there. A pause
  of under five seconds is part of moving; a body still or slow for five
  seconds is new again when it next moves.
- **Followed bodies.** The bodies the lamps notice, track or search for,
  which they name to perception before it looks. Each is described as a mover
  is, whatever its rank or speed, while any part of it is in view, so a lamp
  keeps sight of a mover that stops or is outshone. The state shows them as
  each lamp's `target`.
- **Impacts.** The four strongest knocks in view. A knock is a body whose
  contacts changed its velocity by six cells a second or more in one step:
  the change in its velocity beyond gravity along the push of its contacts'
  impulses, normal and friction, and no more than that push. That counts the
  body struck as well as the one that strikes. It leaves out a body slowed
  without a blow, as by a script, and one its contacts only hold against
  some other pull, which hardly moves. Kinematic and fixed bodies move as
  they are told, so they are never knocked, though what they strike is. The
  contact that pushed hardest places the impact.
- **Signals.** The event under way and the ticks it began and ended, an
  event started over another of its kind counting as a new one; the slots
  whose digit changed, and every slot showing a digit when the font changes;
  whether the ceiling is open; the time of day from the reading; and a
  lightning bolt, from the canopy to what it struck, on the tick it strikes. The
  slots follow the reading, not the cells: during Falling a new minute flags
  its slots while their cells lie on the floor.

The lamps look at the arena's world, which holds the visits and residents,
and at an event's own world while the event simulates apart from the arena:
Falling's, Exploding digits' and Coins' before a player joins, Meltdown's
water lab, and Rain's floats while its duck is in the water. A body is known
by its world's place in that list and by its id, since two worlds may use the
same ids. When a player joins, the arena adopts the event's world, and the
lamps take its bodies for new ones. The crows and the magpie are bodies
(#633), each crow in the arena's world and the magpie in the world the coins
lie in, so the lamps see them as they see anything else that moves.
Aquarium's fish, the water, Tanks' shells, which the duel casts as rays, and
Meltdown's melting cells unless a duck's visit shares the arena are not
bodies, so the lamps do not see them.

Perception only reads. #630 proposed sensor colliders and contact events.
Reading the worlds instead adds nothing to them, applies no forces and claims
nothing, so the scene runs the same whether the lamps look or not, and the
arena need not collect contact events. `PhysicsWorld::body_contact_push`
reads what a body's contacts did in the last step from the narrow phase: the
change their impulses made to its velocity, and the contact that pushed
hardest. A lasting contact also counts what its last substep gave in the step
before, as rapier reports it; for a body resting under its weight that is a
quarter more than the weight, far below a knock. Normal impulses alone are
not enough: in a heap of Tanks' dirt, friction carries much of each grain's
load, and without it the grains at the bottom read as knocked tick after
tick.

A look visits at most 512 bodies across the worlds; the arena holds at most
283, or 370 under Tanks. On the development workstation (`--profile ci`), the
ignored test `what_a_look_costs` timed a look at 512 moving bodies, all in
view, at about 52 µs. In events the 99th percentile was about 10 µs for
Tanks, with up to 92 bodies, 8 µs for Exploding digits and for Coins, and
4 µs for Falling. Over ten minutes of Demo at seed 42 the lamps saw at most
76 bodies, movers on 22% of ticks, and 314 impacts.

**Diagnostics.** The `lamps` block of `clock state --json` carries what the
lamps perceive in `perceived`: `movers`, each with `world` (0 for the arena,
1 for an event's own), `entity`, `role`, `position_milli` and
`velocity_milli` (thousandths of a view unit, and of one a second),
`size_milli`, `age_ticks` and `salience_milli`; `impacts`, each with `world`,
`entity`, `role`, `position_milli` and `strength_milli` (thousandths of a
cell a second); and `event`, `event_began`, `event_ended`,
`changed_digits`, `ceiling_open`, `time_of_day_milli` (thousandths of the
day, truncated), `bolt_milli` (the two ends of a lightning bolt on the tick it
strikes, or `null`) and `bodies_visited`. `spacewars-cli clock state` prints a
`Lamps perceive:` line with the counts, the top mover and impact as
`world:entity/role`, what changed, and any lightning.

The tests in `lamps::perception` cover a fixture ball no lamp code names,
perceived where it is and as it moves, as the diagnostics show it; the most
salient movers first, a newcomer outranking movers long watched though it
shares an id with one in another world, a crowd costing the bound, and
bodies out of view beside or above it left out; a slow body the lamps follow
described behind a crowd of faster ones, and not once out of view or gone;
salience by speed, size and novelty; a mover's age through a pause and after it stops; a dropped ball's
landing, placed where it meets the floor, with the floor's push as its
strength; a light ball struck at rest by a heavy one, which hardly slows; a
kinematic paddle knocking a ball and taking no knock itself; the four
strongest of six landings, and none out of view; no knock for a body a
script stops, in the air or rolling on the floor; no knock for a ball held on
the floor against a pull, and only the floor's blow for a ball a script
throws as it lands; the crow seen flying in the arena's world and the magpie
in the coins' own, where their bodies are; the signals, among them a font
change beside a blank slot and an event started over one of its kind; and six
minutes of Demo with
the lamps blind giving the same events, visits, arena accounting and body
motions every tick and the same frame every second, Steady lamps in both,
since Lively ones act on what they see. The lamps tests run Lively lamps
against Steady ones for the bodies the lamps follow. An engine-rapier test pins
`body_contact_push`: a landing, a resting weight, a sliding box's friction,
and nothing for a fixed, sleeping or unknown body.

#### The lamps' light on the plants (#634)

The lamps light the plants as well as the room. They keep a day by the
reading: from 07:00 to 22:00 they give all their light, from 22:30 to 06:30 a
glow of 3% of it, and through the half hour of dusk after 22:00 and of dawn
before 07:00 they fade and rise without a step. A Clock that does not know the
time keeps the day. The room's own dim light of 50 stays on under theirs.

A lamp's light enters the room under its head, half a rail width below the top
band, so the ceiling the spider spins across that band does not hide it. Its
steady light goes every way, at full sun (1000) where it enters, falling off
gently to nothing 639 m away. As the lamp narrows into a spotlight,
that share of its light goes into a cone along the beam it draws instead:
whole within 40% of the beam's half angle and fading to nothing at its edge, so
the plants in the pool get it and the rest of its side gets less. A flare past
full gives the plants no more, and a lamp that is out gives them none. The
plants' light model shades the lamps' light as it does the sun's: the digits,
the colon and the meridiem label, the actors, the soil and anything else solid
between a plant and the lamp block it (see [shared direct lighting](lighting.md)).

By day, with a clear path, the resting lamp and room light together give the
grass along its corridor at least the 500 a full patch needs on the cabinet,
HyperPixel and portrait displays. A very tall room can put the floor beyond
that threshold. On a 1:4 display the light travels over 540 m to the floor.
The [lamp test](../scenarios/clock/src/lamp_light_tests.rs) uses the reference
pace of one plant step per second. The shelf now takes
[six seconds per step](#an-evergreen-on-the-left-bank).

At 12:34 on the 800×480 display, seed 4242 has 16 grass shoots when the ceiling
closes. Four minutes later the same plants have 15 shoots, all at full health.
Only shoots that have finished flowering fall away in that time, and new ones
grow. Without the lamps the shoots are gone within three minutes
([sunlight opportunity](clock-ceiling.md)).

At night both lamps together give a shoot less than 175 however they look, so
with the room's 50 no shoot gets the 250 it needs. From 22:30 the reference
patch loses its last shoot after 160 seconds and retires after 320. The room
light keeps the moss at full health. While a grass patch still occupies the
floor, a second Grass event opens the ceiling but plants nothing.

In an earlier run before grass could flower, 18 shoots and 64 grass tissues
survived two hours at 12:34. After nightfall the moss spread from 6 columns
to 18 within half an hour as grass died.

The face shades the floor. From a corner, the light to the middle of the floor
has to cross the face, and the digits' bars stop it, so at 800×480, 4:3 and 4.0
each lamp lights the floor from its own corner to about the face's edge and the
face casts one wide shadow between. At 12:34 at 800×480 the left lamp's light
reaches x = −168 and the right lamp's x = 330, on a floor 800 wide. In the 0.25
portrait the lamps hang high over a small face, so the light passes between
the digits and their shadows stripe the floor. A corridor's grass stays in its
own lamp's light unless the face's outer glyphs or the meridiem label reach
over it. A patch planted under the face gets nothing from the lamps and at most
the room's light, which the face above it can block as well.

**Drawing.** Once soil lies on the floor, the floor shows the lamps' light
where it lands, behind anything growing there: warm on the floor's top, with an
alpha of 0.5 there in full sun, and fading out over four soil cells down into
the floor. None of it stands above the floor line. A bare floor shows none of
it. The light is sampled every six ticks, every half cell along each stretch of
floor at the height a mat reads its light, from the same sources and through
the same solids as the plants' light but without the plants' own tissue, so
the floor under a lit patch shows lit. It is drawn in proportion to the light,
in sixteenths of full sun, and changes in four steps from one sample to the
next, so it fades into a shadow over the half cell between them. Each level is
laid over the ones under it wherever the floor gets at least that much, so no
two of its shapes meet edge to edge, where a renderer could fill the edge twice
and draw a seam. Along a lit stretch the light barely changes at 800×480, from
753 near the wall to 722 at the face's shadow, so it is drawn as one level
there; on a 4.0 face it falls from 753 to 488 toward the face. At 12:34 at
800×480 the lit floor's top is drawn at 0.375, in 66 polygons; at 0.25, where
the digits stripe the floor, a frame takes up to 177. At night resting lamps
give the floor 3% of their day's light, about 23, too little to draw, so the
floor shows none of it.
Each living plant is drawn by the light it was last given, on the scale the
eye reads, its cube root, from 55% of its color in no light to all of it in
full sun. A plant grown since its last biology tick and a dead one keep their
colors. The lamps are drawn by how bright what they give looks, so at night at
31% of their day's brightness. The wall keeps its soft glow: the light a lamp
throws on it casts no shadows.

**Cost.** On the development workstation, in the `ci` profile, sampling the
floor took 0.11 ms at 800×480 and 4:3 and 0.15 ms at 0.25, once every six ticks,
against a step of about 0.56 ms with the reference patch growing after its
ceiling closed. A bare floor is not sampled. No cabinet has run it yet.

**Diagnostics.** The `lamps` block of `clock state --json` carries
`output_milli`, the thousandths of their light the lamps give at the reading's
time of day: 1000 by day and 30 at night. `spacewars-cli clock state` prints it
as `output=` on the `Lamps:` line. That makes the state's schema 27.

**Isolation.** `ClockConfig::lamp_plant_light`, on in every ordinary Clock,
leaves the lamps' light out of the plants' as `ceiling_sunlight` leaves out the
sun's. The client turns it off for the `shortage-v1` grass fixture, and when
launched with `SPACEWARS_CLOCK_LAMP_PLANT_LIGHT=0`. The ceiling's normal-speed
aftermath workflows set that, since on the wall clock the lamps would keep
their grass by day. The ceiling and grass contracts whose reference sequences
are the sun's and the room's light leave the lamps out too, in
`ceiling_light_contract`, `grass::contracts` and `grass::succession_contracts`.

**Tests.** The tests in `lamps::light` check the day's hours, and that dawn and
dusk change a second at a time without a step; that at night both lamps, at
any brightness, width and aim and at every aspect, leave every shoot in shade;
that by day a resting lamp with nothing in its way gives 550 or more along its
corridor at every aspect; that a spotlight's cone gives its pool the beam's
whole share and nothing beside it; and that the night's glow still shows.
`lamp_light_tests` runs the Clock: the 12:34 reference patch keeps every shoot
whole for four minutes after its ceiling closes, then from 22:30 loses them
within three minutes and is retired while the moss holds; and a patch planted
under the face gets none of the lamps' light while one beside it grows in it,
with the floor drawn lit over the one and dark over the other, and at night,
when the lamps still give it a little light, not lit at all; and a bare floor
shows none of it. `render::lamp` pins the night's drawn lamps, the plants'
shading and the floor's light: none of it above the floor line, fading into a
shadow in four steps, and no two of its shapes meeting edge to edge. The core
`lighting_contract` pins the cone.

## Clock fonts

Open **Fonts** from Clock settings, in the launcher or the pause menu. The picker has
rendered previews for **Classic** (the original seven-segment face), **Matrix**
(pixel digits), **Sans** and **Serif**. The latter two sample bundled DejaVu
outline fonts into the same 6×9 cell grid at build time. The device renders the
resulting masks without decoding fonts at runtime. Font sources and license
are in [scenarios/clock/fonts](../scenarios/clock/fonts/README.md).

Choose a face for a fixed display. **Include** chooses the faces eligible for
**Rotate each minute**; the last included face cannot be removed. Rotation
avoids repeating the current face when multiple choices remain. It uses a
separate seeded random stream, so changing the font pool does not change the
automatic event sequence. Changes wait until any active timed effect finishes.
The preview shows each face immediately, even while an effect is paused.

Launcher choices save when starting Clock. Live choices save as they apply and
survive restart. Existing settings default to Classic with rotation off. The
saved `[clock.fonts]` table contains `selected`, `rotate` and a nonempty list
`pool`, using the names `classic`, `matrix`, `sans`, and `serif`. This catalog
does not yet include importing user-supplied font files.

All digit effects, collision shapes, collecting rain ledges and marquee time
content consume the same glyph masks. Falling retains seven stable pieces per
digit; Explosion and Meltdown have room for all 216 grid cells plus AM/PM.
Denser rain faces reserve space for their maximum lit-cell release and batch
runoff proportionally, retaining the 1100-parcel ceiling. Heavy-rain tests cover
all faces, three layouts and three seeds through a wet time change, checking
full delivery, water conservation and bounded source backpressure.

| Font picker, 800×480 | Serif face, 800×480 |
| --- | --- |
| ![Clock font picker fixture](screenshots/clock/hyperpixel-font-picker-fixture.png) | ![Sampled Serif clock fixture](screenshots/clock/hyperpixel-serif-clock-fixture.png) |

These are production-renderer fixtures. Regenerate all four faces and the
picker at 800×480, 1024×768 and 480×800 with:

```sh
SPACEWARS_FONT_ARTIFACTS=/tmp/clock-fonts \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  clock_fonts_picker_and_faces_render_and_select_across_device_layouts
```

The display-backed functional test
`clock_fonts_save_live_choices_and_survive_restart` exercises the picker from
both entry points, pool editing, rotation, live application and saved restart.
Public UI screens are `launcher.clock-fonts` and `pause.clock-fonts`, with
`clock.fonts.select.{name}`, `clock.fonts.pool.{name}`, `clock.fonts.rotate`, and
`clock.fonts.back` controls. On pause, `pause.clock.fonts` on the Look page
(`pause.clock-look`) opens the picker, and `clock.fonts.back` returns there.
Clock state reports `active_font` separately from the configured
`settings.fonts`, since a timed effect can delay application.

**Font validation (2026-09-28):** The affected common, water, Clock, client,
control and CLI suites passed 892 tests. Four display-backed workflows also
passed: font selection/persistence, general live controls, Marquee and Duck.
The production-renderer fixtures cover all four faces in three layouts.

Release `b25e8a7` was built with Yocto and fast-deployed to `spacewars.local`
(800×480, raster 2×). The installed client, running executable and CLI matched
the bundle; the client SHA-256 begins `42f9a3acfa08d901`, and the CLI SHA-256
begins `a1f792edd6bef229`. The service remained on PID 22697 with zero unexpected
restarts. The live picker and Serif face were captured, and Matrix ran Heavy
Rain at approximately 60 FPS / 60 UPS (59.8 during the shower, 60.1 during
drainage). Selecting Classic while Rain was active preserved Matrix until the
effect completed, then restored Classic. The final idle sample reported 60.1
FPS / 60.1 UPS. These are device smoke checks, not a sustained benchmark.

Every pre-existing saved setting matched the backup after verification. Only
the default `clock.fonts` table was added. Clock was left running with Classic,
rotation off, Demo events and the date visible.

| Font picker on the device | Sampled Serif on the device |
| --- | --- |
| ![Font picker on HyperPixel](screenshots/clock/hyperpixel-font-picker-device.png) | ![Serif clock on HyperPixel](screenshots/clock/hyperpixel-serif-clock-device.png) |

[Matrix with Heavy Rain on the device](screenshots/clock/hyperpixel-matrix-rain-device.png).

## Optional weekday and date

Enable **Clock → Scenario Settings → Look → Date**, or **Pause → Settings →
Look → Date**, to display a quiet line such as `FRIDAY · SEPTEMBER 25` in the upper band.
It defaults to **Off**, including when loading older settings. The saved
`clock.show_date` boolean is independent of 12/24-hour format and event cadence.
Keyboard, controller, touch and guarded CLI UI activation use the same controls:
`launcher.settings.clock.show-date` and `pause.clock.show-date`.

The first pass uses English weekday/month names and omits the year from the
visible line; it is not a calendar screen or a new scheduled event. The label
stays live through Rain, Falling, Meltdown and Marquee without becoming debris.
Event notices temporarily replace it, and controlling a duck gives the upper
band to the player label. Dismissing the duck restores the current date.

The host takes **one local timestamp** for both date and time. A validated
Gregorian `ClockDate` travels in the same typed `ClockReading` action; the
scenario does not read wall time or guess that a day elapsed. Midnight,
month/year rollover, leap days, timezone changes and backward corrections use
the latest supplied reading. Years 1–9999 are supported; a missing or unsupported
date hides the label while preserving the ordinary clock. Time-only test and
benchmark readings remain supported. Dated readings distinguish a genuine
near-contiguous midnight from a multi-day correction when deciding to animate
Digit Slide. Pause still freezes the scenario; resume/control synchronization
uses the current local date without replaying missed days.

The formatted label is cached until the civil date changes. When visible it
adds **one text primitive**, no bodies, water supports, timers or randomness.
Toggling it neither advances an event nor replaces its physics. `clock state`
reports `date` as `[year, month, day]`, `date_label` (even when hidden) and
`settings.show_date`.

Coverage includes a full 400-year Gregorian-cycle comparison against Chrono,
month/year/leap-century boundaries, local UTC offsets, repeated DST-hour readings,
atomic/malformed actions, settings migration and persistence, every event's
paused state, both render adapters and real Slint text pixels at 800×480,
1024×768 and 480×800. Export the display-free native-renderer previews with:

```sh
SPACEWARS_CALENDAR_ARTIFACTS=/tmp/clock-calendar \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  clock_calendar_date_renders_in_band_through_native_text_overlay
```

Release-device smoke check: `sw-picade-2.local` (1024×768, 12-hour) and
`spacewars.local` (800×480 HyperPixel, 24-hour) both displayed the date cleanly
in captured screenshots and reported approximately 60 FPS/UPS. Existing settings
migrated with Date Off; enabling it through the live controls persisted only
`clock.show_date = true`, preserving each device's other preferences.

Actual device screenshots from that release build:

| Picade, 1024×768 / 12-hour | HyperPixel, 800×480 / 24-hour |
| --- | --- |
| ![Clock date on sw-picade-2](screenshots/clock/picade-calendar-date.png) | ![Clock date on spacewars HyperPixel](screenshots/clock/hyperpixel-calendar-date.png) |

## Unknown time (#257)

When nothing vouches for the time, the Clock shows `--:--` instead of a time it
can't trust: a dash in every slot, in the selected font, and a colon that stays
lit. There is no date line and no AM/PM in either format, and Auto shows Normal.
The time format and the font keep their settings.

**Who vouches for it.** On the Pi kiosk the client asks the device service
(#256) through `/run/spacewars-system/status.sock`, on a thread of its own:
at once, and then once a second. The Clock's first frame waits at most a
quarter of a second for the first answer, so a service that answers promptly
opens the Clock on its time, and a stuck one can't hold it up longer. The
service vouches for the time after a confirmed network sync or a retained RTC,
and `engine-os-manager status` shows its verdict as `time.usable`. Until an
answer comes, and once 5 seconds pass without one, the time is unknown: a
kiosk never falls back to its own clock because the service is missing. The
service restarts 5 seconds after a crash, so a restart shows `--:--` until it
answers again. A desktop keeps its OS clock, and tests never ask the
service. `SPACEWARS_CLOCK_TIME=unknown` previews `--:--` anywhere, and
`SPACEWARS_CLOCK_TIME=host` trusts the host's clock on a kiosk.

Once the service has vouched for a running clock, Wi-Fi going off, a failed
check or a sync more than 48 hours old don't take that away; only an
unexplained jump of the system clock does. The sync's age shows in
`engine-os-manager status`, never on the face. The service doesn't yet trust
an RTC across a reboot, since no board's retention is qualified, so a kiosk
shows `--:--` from boot until its first network sync.

**What the Clock does.** The client sends `ClockAction::set_time_unknown()`
(kind 9, a version and nothing else) in place of a reading, and saying it again
changes nothing. The scenario drops its reading and date and puts `--:--` on the
face the way it follows any new reading, so an event in flight runs its course
and settles on the dashes, its water and debris cleaned up as usual. The
explosion's warning and the coins' minting hold the old time whole before
anything moves, so they end at once. A slot machine reel that has already
stopped shows the dash at once instead of its digit, and its new digit at once
when the time returns.

**What waits.** While the time is unknown, the events that move, reshape or
replace the digits wait for it: Falling, Meltdown, Marquee, Digit Slide,
Explosion, Cell Swap, Slot Machine and Coins, whose effect is `digit-geometry`
or `content`. The rest of the scene carries on as usual. The duck, crow and
spider visit, Rain, Aquarium, Grass, Tanks and Color Cycle run on schedule and
on request, and a player's duck comes and goes. The schedule leaves the
waiting events out instead of queueing them, so with nothing else enabled it
schedules nothing. A preview, `clock trigger` or Next that asks for one of
them says "Digit events wait until the clock knows the time"; Next skips them
when anything else is enabled. The lamps hold the light of the last reading
instead of jumping to the day; a Clock that has never known the time keeps the
day.

When the time comes back, the face shows the latest reading straight away, with
no Digit Slide out of the dashes and no replay of the minutes it missed. The
digit events return to the schedule, which starts a fresh wait if it is idle
rather than fire a deadline that passed meanwhile. Pause freezes the scene as
usual; the client keeps watching the service, and resume uses its latest
answer.

**The dashes.** Classic lights its middle bar. Matrix uses its 5×7 hyphen,
three cells wide and two tall, which sits a column right as Matrix's other bars
do. Sans and Serif use their fonts' hyphens, which `build.rs` centres in the
digits' box before sampling and makes symmetric about the slot's middle; both
come out four cells wide in the middle row. Every dash lies inside its font's
digit cells, so it lights only cells the face already draws dim.

| Classic, 800×480 | Matrix, 800×480 |
| --- | --- |
| ![The Classic face showing --:-- at 800x480: four cyan middle bars and a lit colon over the dim cells](screenshots/clock/unknown-time-800x480-classic.png) | ![The Matrix face showing --:-- at 800x480: four three-by-two cyan blocks and a lit colon](screenshots/clock/unknown-time-800x480-matrix.png) |

| Serif, 1024×768 | Sans, 480×800 |
| --- | --- |
| ![The Serif face showing --:-- at 1024x768](screenshots/clock/unknown-time-1024x768-serif.png) | ![The Sans face showing --:-- in the 480x800 portrait](screenshots/clock/unknown-time-480x800-sans.png) |

**Diagnostics.** `clock state --json` carries `time_unknown`. While it is true,
`reading`, `date` and `date_label` are null, and so is every slot of
`display_digits`. Each entry of `events` carries `blocked_by_unknown_time`,
true for the events that wait. In `slot_machine.target_digits` and
`cell_swap.to_digits`, 10 stands for a dash. The state's schema is 29.
`spacewars-cli clock state` prints `Time: unknown, showing --:--`.

**Tests.** The scenario's `unknown_time_tests` hold:

- the action's encoding;
- every font's dashes, with no date or AM/PM in either format, the same whether
  the clock started unknown or lost its time;
- a steady colon, and a new font reaching the dashes;
- the time returning without a slide;
- repeated updates changing nothing during Rain;
- which events wait;
- the digit events waiting through a minute of Demo with no notice on its own,
  every request for one answered with the notice, a fresh wait once the time
  returns, and nothing starting when the time is lost a tick before a
  deadline;
- the rest of the scene carrying on: three minutes of Demo, every other event
  on a preview and a trigger, and Next, all over the dashes;
- a refused Next leaving an open grass ceiling be;
- a player's duck joining while the time is unknown, and one that joined
  before being sent home once it's lost;
- the lamps holding their light;
- every timed event losing the time as it starts and at 5, 50 and 90%, never
  resting on the old time again and ending exactly like a clock that never
  knew it;
- Cell Swap and Marquee's clock presets taking the dashes at once;
- every timed event getting the time back mid-event and ending like a clock
  that only ever knew the new time;
- a stopped reel showing the dash, and its digit again when the time returns,
  and visits carrying on.

`font_tests` holds each font's dash. In the client, `unknown_time_tests` checks
the state report and the adapter's actions, and rasterizes every font at
800×480, 1024×768 and 480×800: one thin band across the middle of the digits,
and no AM/PM. `ipc` checks that `clock trigger` refuses only the digit events,
with the reason, and `host` that a live trigger of one is turned down while the
pause menu's preview still reaches the Clock. `time_source` tests the watcher against a stand-in service,
including the first answer arriving before the first frame and a service that
never finishes its answer holding the first frame up only briefly, and
`spacewars-control`'s `device_time` tests the socket reader. Set
`SPACEWARS_CLOCK_ARTIFACTS` to save the pictures; the ones above come from
`every_face_draws_its_dashes_in_the_rasters_pixels`.

## Themes (#455, #460, #457, #458, #461)

A theme is the look the Clock wears. **Normal** is the cyan face the Clock has
always had. **Christmas** (#460) makes the digits warm white over pine-dark
cells, turns the date line and the AM/PM mark holly red, and hangs a string of
colored lights in swags just under the canopy. If there's a
[grove](#growing-an-evergreen), warm white lights glow among the branches.
The wall, floor, wood and lamps keep their own colors.

Which theme shows comes from a choice and the latest reading. **Auto** wears a
season's theme on that season's nights, from 18:00 until 06:00 the next
morning, and Normal at all other times. A night belongs to the date of its
evening. December's first night starts at 18:00 on December 1, and its last
runs until 06:00 on January 1; the small hours of December 1 still belong to
November's last night. Auto needs a dated reading and wears Normal without one.
**Normal** or **Christmas**, chosen outright, holds at every date and time, and
with no time at all. The theme follows from the choice and the reading alone,
so a repeated hour, a skipped one or a correction either way takes the latest
reading's theme, and no missed night is made up.

**Changing theme (#457).** A new theme fades in over half a second of the
Clock's own time, 30 ticks. The digits, their dark cells, the date line and the
AM/PM mark mix from the colors on show to the new theme's. The canopy string
and tree lights fade with them. The fade moves only while the Clock runs, so
a pause holds it where it is and play carries it on. A reading or a choice that
leaves the theme as it is doesn't start it again, and a change partway through
turns back from the colors on show, so nothing jumps. The Clock opens on its
theme with no fade, so starting it or coming back to it never flashes Normal.

**Events wear the theme.** Every event draws the face in the theme's colors:
the minute's slide, Falling, Explosion and Coins and their return, Meltdown's
solid blocks, Rain, the Aquarium, Cell Swap, the Slot Machine, Grass, Tanks and
every Marquee. Color Cycle still runs its excursion, leaving the theme's colors
and coming back to them. A marquee's Cycle, Sweep and Chase light the theme's
colors as they lit the cyan, and Explosion's warning still pulses amber. Water,
coins, fish and the visitors keep their own colors. A notice, or a player's
`P1 DUCK` tag, stands in for the date line, so it wears the date line's color.
An event running when the theme changes carries on with the same ID, age and
cooldowns, and ends on the theme the Clock wears by then.

A theme is presentation only. It takes no event slot, draws none of the
scheduler's random numbers, and leaves the residents, the visitors and the
physics as they are. Changing it restarts and cancels nothing. The string of
lights is wall art: it is no body, no surface and no light source, so no plant
grows by it and the lamps never see it. It draws on the wall's layer, right
after the wall, so everything in the room shows in front of it: the face, the
creatures, the water, the bolt and the frame. A lightning flash lights its
wire, clips, sockets and bulbs with the wall, and leaves their glow alone.
While the string fades in or out, a flash lights it just the same, only as
faint as the fade.

The string runs from one side rail to the other just under the canopy. It is
tied to each rail and pinned to the wall between swags by small clips, so it
never moves. Nothing of it touches the canopy, so neither the spider's hatch
nor the ceiling's openings, which come and go there, ever leave it hanging
from a hole. Its swags are about seven rail widths wide and up to 1.4 deep, with
three bulbs to a swag, red, gold, green and blue in turn. A room gets 2 to 16
swags, so the string draws at most 16 wires, 15 clips and 48 bulbs. Each bulb
is a three-step glow, a socket, the bulb and its hot core, so the string adds
at most 319 primitives.

| Normal | Christmas |
| --- | --- |
| ![The 9:34 PM face on Thursday, December 24, in Normal: cyan digits over dark unlit cells, with a pale teal date line and PM mark](screenshots/clock/theme-800x480-normal.png) | ![The same face in Christmas: warm-white digits over pine-dark unlit cells, a holly-red date line and PM mark, and red, gold, green and blue bulbs swagged under the canopy](screenshots/clock/theme-800x480-christmas.png) |

Christmas at [1024×768](screenshots/clock/theme-1024x768-christmas.png) and in
the [480×800 portrait](screenshots/clock/theme-480x800-christmas.png).

| Color Cycle in Christmas | Explosion in Christmas |
| --- | --- |
| ![Color Cycle setting out from the theme's colors under the string: the warm-white digits and colon turning pale pink on their way to violet, over pine-dark cells, with a holly-red date line and PM mark](screenshots/clock/theme-800x480-christmas-color-cycle.png) | ![An explosion in Christmas: warm-white pieces scattered across the room and piled on the floor, over the pine-dark guides](screenshots/clock/theme-800x480-christmas-explosion.png) |

| Clock Chase in Christmas | Halfway from Normal to Christmas |
| --- | --- |
| ![The Clock Chase marquee in Christmas: a gold trail running over warm-white cells, the others dimmed](screenshots/clock/theme-800x480-christmas-marquee.png) | ![The middle of the fade: mint digits halfway between cyan and warm white, a mauve date line and PM mark, and the string half lit](screenshots/clock/theme-800x480-fade.png) |

**Setting.** **Theme**, in Clock's Scenario Settings and in the live Clock
Controls, is Auto, Normal or Christmas. Auto is the default, and settings saved
before there was a Theme read as Auto. Auto wears Christmas on December nights,
from 6 pm on each December evening until 6 am the next morning, so its last
night ends at 6 am on January 1; at any other time it wears Normal. While the
time is unknown, Auto shows Normal, since there is no date to pick by (#257).
Normal and Christmas hold all year, and a chosen Christmas dresses the `--:--`
face. Halloween's look (#456) and its October nights wait until next year, and
until then no Halloween choice is offered.

In both Scenario Settings and the pause menu's Settings, Theme is on the Look page,
between Date and Lamps. Left and Right, or a tap on its ‹ or ›, step it, and A
or Enter moves it on. While Theme is selected, the line under the rows, where
each row says what it does, says what Auto does: "Auto: Christmas on December
nights, 6 pm to 6 am."

| Pause menu | Scenario Settings |
| --- | --- |
| ![Theme Christmas, selected, on the paused Clock's Look page, with "Auto: Christmas on December nights, 6 pm to 6 am." under the rows](screenshots/clock/theme-800x480-live-controls.png) | ![Theme Christmas, selected, on the Look page of the launcher's Clock settings, with the same line under the rows](screenshots/clock/theme-800x480-launcher-controls.png) |

Both at [1024×768](screenshots/clock/theme-1024x768-live-controls.png)
([settings](screenshots/clock/theme-1024x768-launcher-controls.png)) and in the
[480×800 portrait](screenshots/clock/theme-480x800-live-controls.png)
([settings](screenshots/clock/theme-480x800-launcher-controls.png)).

The theme is saved with the other settings, through the same guarded path, so
it stays across a restart, a change of scenario and a new day, and a failed
save reports as theirs do. The live controls change settings while the Clock is
paused: the face heads for the new theme and holds its fade at the start, and
the fade's half second runs once the Clock does. Switching back to Auto goes by
the latest reading, without waiting for the next. A change of theme changes
only the look.
Fixtures still choose a theme through `ClockConfig::theme`, which is Normal
unless they choose another. The development variable `SPACEWARS_CLOCK_THEME` is
gone, and so is the action that carried a theme on its own (kind 10, which is
not reused): the theme travels with the other settings in Configure.

**Diagnostics.** `clock state --json` carries the choice as the settings'
`theme` (`auto`, `normal` or `christmas`) and a `theme` block: `theme`, the
theme the face wears now or is fading to; `auto`, the theme Auto would wear at
the latest reading; and `fade_milli`, the thousandths of the fade's half second
gone since the theme last changed, 1000 once it is over. A pause holds it.
Text `clock state` prints them on one line:

```text
Theme: Auto; wears=Christmas auto=Christmas fade=1000
```

**Cost.** At 800×480 the string adds 219 primitives to the idle face's 472: 11
wires, 10 clips and 33 bulbs. Building the frame takes about 7.5 µs more (19.5
against 12.0 µs), and rasterizing it 0.10 ms more (0.97 against 0.88 ms, 11%),
each the median of 200 frames on the development machine. At 1024×768 it adds
159 primitives and 0.13 ms (1.67 against 1.54 ms), and at 480×800 119
primitives and 0.05 ms (0.94 against 0.89 ms). The bulbs' glows are most of it.
A fade draws the same primitives as Christmas, only fainter.

The string adds the same primitives to every frame of every event, and about
the same raster time. In one seeded run, Rain's worst frame, the heaviest of
any event but Tanks, goes from 1679 to 1898 primitives at 800×480 (1.23 against
1.13 ms) and from 1642 to 1801 at 1024×768 (2.01 against 1.88 ms). That passes
the 1800 this page gives as the Clock's frame ceiling, which only
`presentation::tests::all_recipes_are_bounded_deterministic_clipped_and_restore_the_exact_face`
holds a frame to; Tanks passes it in Normal at every aspect.

[Christmas qualification](clock-christmas-validation.md) has the theme on a
Pi 4 and a Pi 5 cabinet. Every theme held the display's full rate, at rest,
during Rain and through the fade, and the string added about 1 ms of loop CPU
on the Pi 4 and 0.3 ms on the Pi 5. The report also gathers the tests behind
each rule, with pictures of every font and five events at each screen size.

The tests are `theme::tests`, `render::string_lights::tests`,
`presentation::tests::every_lighting_starts_from_the_looks_colors_and_cycles_back_to_them`
and the day-before cases in `calendar_tests`. The theme's tests hold December's
boundaries, the new year, undated and absent readings, the fixed choices and
the IDs, and the fade:

- its half second, easing in and out, and a change partway through turning back
  without a jump;
- a pause and a resize holding it, and repeated readings leaving it alone;
- rapid changes never jumping, and settling on the last;
- unknown time taking Auto to Normal and back, with no reading made up;
- the first frame wearing the theme at once;
- the settings carrying each choice, and the old theme action refused;
- the state reporting the theme, what Auto would wear and the fade, held by a
  pause and running after it, and Auto at an unknown time;
- a Demo-profile twin that changes theme a dozen times through the settings,
  during this seed's events and between them, while a player sits in and the
  host pauses, keeping the same events, IDs, ages, cooldowns, visitors, bodies,
  surfaces, plants, ceiling and lamps, tick for tick, and the same frame once
  it is back on Normal.

The string's tests hold:

- its place from rail to rail under the canopy, clear of the face, at seven
  aspects, in both time formats and every font;
- that nothing of it reaches the canopy, and the hatch nothing below it, across
  241 aspects;
- its bounds and its bulbs' colors;
- a theme changing only the face's colors, on a wall that is otherwise the
  same;
- Clock Spin's cells passing in front of it, and a flash lighting it;
- the minute's slide keeping the theme's face;
- every event, every marquee preset and every visit in three twins. One wears
  Normal. One wears Christmas from its first frame: the same scene with only
  the face recolored, and nothing of Normal's face. The third turns between
  them every two-thirds of a second, so it is fading through most of the
  event. In the middle of a fade, every color on its face is exactly the
  fade's share of the way between the twins' colors there. Once a fade is
  over, it draws exactly what its twin draws, and each ends on the theme it
  was last given. All three keep the same world, tick for tick, as the
  Demo-profile twin compares it: the event, its bodies, the visitors, the
  residents and the plants;
- Auto's turn at 18:00 and at 06:00, in the middle of the minute's slide;
- a notice and a player's tag wearing the date line's color through a fade;
- the string fading in and out whole, each part as faint as the fade, and a
  flash lighting it at every step of the fade as it lights the whole string;
- the string coming down with the night, after its fade.

In the client, `theme_tests` rasterizes Normal, Christmas and a 12-hour
Christmas and finds every bulb color only in Christmas. It also checks both
render adapters and looks for gold pixels in each crown at the start of
snowfall and as the snow settles on four layouts.
`ui_render_tests::clock_themes_dress_the_date_line_through_native_text_overlay`
draws each theme's 12-hour face with its date line in real Slint text, red only
in Christmas.
`ui_render_tests::clock_events_and_a_change_of_theme_wear_the_theme_in_real_pixels`
draws Color Cycle, Explosion and Clock Chase in both themes, finds Normal's
cyan in each Normal picture and in no Christmas one, and draws the fade at its
middle. Set `SPACEWARS_CLOCK_ARTIFACTS` to save their pictures; the ones above
come from the last two, and the controls' from
`ui_render_tests::the_theme_control_and_what_auto_does_show_on_both_settings_pages`,
which draws the Look page of both menus with Theme selected at each size. It
finds the line about Auto only while Theme is selected, and as wide at every
size, so no size cuts it short.

The setting's tests are
`settings::tests::theme_is_auto_in_old_settings_and_round_trips_every_choice`,
`clock_settings_table::tests::every_step_moves_one_value_and_wraps_at_either_end`,
`clock_settings_table::tests::stepping_a_setting_changes_only_its_own_fields`,
`clock_controls::tests::launcher_rows_step_their_settings_and_keep_them_on_the_pages`,
and a functional test through the public controls.
`clock::live_clock_controls_preserve_events_preview_and_persist_across_restart_and_relaunch`
chooses Christmas on the paused Look page while saving fails. It finds
the face heading for Christmas with its fade held at the start, and the failure
on the page. The next change, to the lamps, saves the theme with it. After
Color Cycle's Play the fade has run its course, and Christmas is back after a
restart and a relaunch.

## Events

Choose **Clock → Settings → Event Profile** using touch, keyboard, or gamepad.
The **Falling**, **Color Cycle**, **Meltdown**, **Duck**, **Crow**, **Marquee**, **Rain**, **Explosion**, **Aquarium**, **Cell Swap**, **Grass**, **Slot Machine**, **Spider**, **Coins**, **Tanks**, **Chess**, **Snow**, **Evergreen**, **Cocoa**, **Game of Life**, **Counting Sheep**, **Calendar** and **Night Sky** controls select the periodic event mix.
**Digit Slide** enables minute-change transitions, **Santa** enables the calendar-triggered Christmas Eve midnight visit, and **New Year** enables the New Year's Eve 10-second countdown and midnight fireworks. All switches
default to On and are saved with the other Clock settings. These values
can also be changed live through **Pause → Settings → Events**, without relaunching.

| Profile | Idle wait before selecting an event |
| --- | --- |
| Off | No automatic events; manual triggers and menu previews remain available |
| Calm (default) | Seeded 45–75 seconds |
| Demo | Seeded 6–10 seconds |

One global periodic schedule selects one enabled, eligible event, avoiding the previous
kind when another is eligible. Adding event types does not multiply the trigger
rate. Timed animations never overlap. Duck, Crow and Spider are admissions into separately
timed visits: admitting one from idle immediately releases the animation slot into cooldown,
so an ordinary subsequent event can play on its course. Chess is a visit too, but it
holds the slot, as Tanks and Counting Sheep do, until its birds and their board have gone
([When the birds come](#when-the-birds-come)). After completion or cancellation, there is a shared
2-second cooldown, followed by a new idle wait for periodic events. Digit Slide
preserves the pending periodic deadline instead of restarting that wait; a
deadline reached during the slide runs after cooldown. Each kind also has an automatic
reuse delay; the scheduler waits longer if no enabled event is eligible yet.
With all switches Off, no automatic event is scheduled. Older settings files
retain their existing switches and default missing event switches to On;
the Off profile still disables every automatic event.

| Event ID | Effect | Duration | Automatic reuse delay after completion |
| --- | --- | --- | --- |
| `falling` | Digit geometry / rigid bodies | 7.6 s fall + 3.25 s reform | 30 s |
| `color-cycle` | Appearance only | 6 s | 15 s |
| `meltdown` | Individual cells, pooling water and drain | 6.5 s melt + 8.7 s drain + 3.25 s reform | 40 s |
| `duck` | Admit one independent floor-course runner | 68 s visit, exit appears 39 s after spawn | 30 s after departure |
| `marquee` | Composed content motion and lighting, no physics | 12 s, including 0.75 s fades | 20 s |
| `digit-slide` | Changed digits roll down inside clipped slots, no physics | 1.73 s | 2 s |
| `cell-swap` | Occupied cells shuffle or exchange mirrored positions, no physics | 1 s, plus up to 0.25 s to reconcile a changed time | 20 s |
| `rain` | Variable showers, pools and a passive rubber duck | 20 s rain + 43.4 s drain + 2 s cleanup | 45 s |
| `crow` | One visitor with wingbeat flight, perching and hopping on lit digit tops | At most 32.8 s, including departure | 30 s after departure |
| `explosion` | Individual digit/AM-PM blocks scatter and bounce | 0.6 s warning + 6.2 s burst + 2.6 s reform | 45 s |
| `spider` | One visitor on a silk line, climbing and swinging on the digits in the run's arena | At most 65 s including departure, with up to 22 s more to finish leaving | 30 s after departure |
| `coins` | Lit cells turn into coins that drop, roll and pile; a magpie carries three or four off, and the rest fly home | 0.6 s minting + 7 s cascade + 34.3 s gathering + 2.6 s reform | 45 s |
| `tanks` | Two CPU tanks duel on destructible hills below the reading, whose lit cells stop their shells | At most 129 s, including entry, a sudden death and departure | 120 s |
| `chess` | A duck and a crow play a slow game of chess below the reading, in the run's arena | At most 10 min, including setting up and leaving | 120 s after departure |
| `life` | [Game of Life](#game-of-life) on the face and garden | Up to 16, 30 or 52 s | 120 s |
| `counting-sheep` | [Six sheep jump a wooden fence](#counting-sheep) below the time | 30 s | 120 s |
| `calendar` | [This month with today highlighted](#calendar) and a small clock | 15 s | 60 s |
| `night-sky` | [Twinkling starfield, Aurora Borealis curtains, shooting stars, and digit-bouncing molten meteorites](#night-sky) | 32 s (2.5 s arrive + 26.5 s show + 3 s fade) | 45 s |

Falling, Meltdown, the Digit Slide, the drains of Rain and the Aquarium, and
the spider's visit go at the display's pace, so the table gives their lengths
on the cabinet. A meter is a quarter of the face's pitch, so the room is more
meters tall where the face is small in it, as in portrait, and a fall across
it takes longer. These events take as much longer as that fall does, by the
square root of the cabinet's meter over the display's: 0.89 times as long on
the HyperPixel, 0.87 times at 16:9, 0.77 times at 4:1 and 1.49 times in
portrait. Falling lasts 9.7 s on the HyperPixel and 16.2 s in portrait,
Meltdown 16.5 s and 27.5 s, the Digit Slide 1.55 s and 2.58 s and Rain's drain
38.8 s and 64.7 s, and a spider's visit lasts at most 58 s and 97 s, with up
to 20 s and 33 s more to finish leaving.

### Calendar

Pause Clock and choose **Events → Calendar**. The large digits fade out for
one second. The current month stays in view for 13 seconds, then fades back
to the latest time in one second. Today has a gold square. Saturday and
Sunday have gold headings, and the time at the top follows the usual 12- or
24-hour setting. At midnight the date, highlight and time change together,
even if that means turning the page to a new month.

![At 11:59 PM on September 30 the highlight is in the sixth row, under Monday. A tree is still growing beside the calendar.](screenshots/clock/calendar.png)

Calendar waits for a quiet room. A visitor, a player or an event already in
progress keeps its place. If Calendar cannot start, the chooser stays open
and explains why. There is no pending request. Plants keep growing behind
the page. A new visitor cannot join until the page closes. Choose **Next
Event** to return to the digits early. Pausing freezes the fades and the
15-second timer while the date and time stay current.

**Settings → Look → Week starts on** puts Monday (the default) or Sunday
in the left column. Changing it while paused rearranges the current month.
**Show Date** controls the ordinary date line independently.
The **Settings → Events → Digits → Calendar** switch defaults to On for
both new and existing installs.
Calm and Demo share the usual event schedule, with a 60-second wait before
Calendar can come up again. A manual visit works with this switch or the
event profile off.

Calendar needs a trusted reading with a local date and at least 360 × 320
logical pixels within Clock's supported aspect ratios. If either becomes
unavailable, the page closes immediately. The clock shows the current time
or its usual unknown-time face. A later correction never replays the visit.

To try a complete visit in a quiet Clock with the control socket enabled, run

```sh
spacewars-cli clock trigger calendar --json
spacewars-cli clock wait --event calendar --phase presenting --json
spacewars-cli clock state --json
spacewars-cli clock wait --lifecycle cooldown --timeout 25s --json
```

The `calendar` object reports elapsed `ticks` out of 900, `phase` (opening,
presenting or closing), `opacity_milli`, local `date` as year, month and day,
formatted `time`, `week_start` and `today_index`. Index zero is the top left
day cell. September 30, 2024 falls at index 35 with Monday first. The object
is null outside the visit. The event catalog's `blocked_by_calendar` gives
the reason when applicable (`active`, `busy`, `no-date` or `too-small`).

#### Checking the month in the client

The native renderer test compares September 1 and 30 in two six-row
months. The first day starts at the top right, and the 30th ends at the
bottom left. Run it to export PNG and SVG pairs for both week starts at
all three display sizes. Leave the output directory outside the checkout.

```sh
SPACEWARS_CALENDAR_ARTIFACTS=/tmp/clock-month \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  clock_calendar_month_moves_today
cargo test --locked -p scenario-clock --profile ci --lib -- events::month::
```

For a live comparison, start a fresh client with
`SPACEWARS_CLOCK_ARENA_FIXTURE=evergreen`, turn the event profile off and
try the commands above. Check that the tree is still present when the
large digits return. For an automatic visit, enable only Calendar, then
choose Demo or Calm. After the visit, the catalog's
`automatic_ready_at_tick` for Calendar is 3,600 ticks past the end.

Desktop checks used Xvfb for the software and OpenGL clients, with Mesa
llvmpipe for OpenGL. Simulated keyboard, gamepad and pointer input reached
Calendar through Events. With only Calendar enabled, Demo started at tick
420 with seed 4242 and Calm at tick 3,060 with seed 4243. Both returned to
Clock after 900 ticks. A Windows GNU build under Wine also completed an
automatic visit, highlighting Thursday, December 24, 2026.

The table compares software rendering on a Ryzen 7 9800X3D. Each run used
an empty room, steady lamps, Classic digits and a local reading crossing
from September 30 to October 1, 2024. For each run we measured the 95th
percentile across 780 frames and report the median of three runs.
Timings cover frame construction and rasterization to RGB during the
13-second hold. Window presentation is outside the sample.

| Logical pixels | Ordinary time | Calendar |
| --- | ---: | ---: |
| 800 × 480 | 1.76 ms | 0.93 ms |
| 1024 × 768 | 2.94 ms | 1.81 ms |
| 480 × 800 | 1.60 ms | 1.35 ms |

The page and time buffers reserve 1,120 strokes together, about 39 KiB
on this build. This example used 850 strokes before midnight and 863
afterward. The busiest 800 × 480 frame during a fade contained 1,477
primitives including the room. An ordinary simulation tick between reading
changes made the same six allocations with or without Calendar. The
Pi 4/Picade and Pi 5/HyperPixel still need checks of physical controls,
readability, memory use and frame pacing on the devices.

### Counting Sheep

Pause Clock and choose **Events → Counting Sheep**. A small fence rises
from the floor. Six sheep come in from one side and take turns jumping it.
Watch the brass plate below the fence. The number goes up and a stud
lights when the back of a sheep clears the far rail with its feet above
the wood. The last sheep walks out with the six still showing, then the
fence and plate sink into the frame.

![At noon the fourth sheep is over the rail. The plate still shows three because the back feet have yet to cross.](screenshots/clock/counting-sheep.png)

Watch the honey-colored sheep stop to size up the fence and back up for
a running start. The silvery one nods as it trots. A quick runner can
make up ground on the way in, and the show-off tucks its feet for a
particularly high jump. Each landing kicks up a puff of dust. The fleece
and bell keep moving for a moment after the hooves touch down.

On a clear center course with room for the full jumps, about one visit
in eight ends with a charcoal sheep. It might peek in, back out of sight
and race in again. Or it might bump the rail and fall asleep against it.
The counter waits at five through either routine.

A visit takes 30 seconds of play. The menu freezes it, including a jump
in progress. Switching desktop windows leaves Clock running unless you
pause it first. The clock can change minutes, switch from AM to PM or
show an unknown time during the visit. **Next Event** packs the visit away
early. To change automatic visits, go to
**Settings → Events → Visitors → Counting Sheep**. Calm and Demo use the
shared schedule and wait at least two minutes before selecting sheep again.
You can still start a visit yourself with the switch or the whole profile off.

The sheep need a quiet room with continuous, dry ground. Clock checks
the run from door to door, including headroom under the digits and AM/PM.
It can take lower jumps, move the fence aside to clear an overhang or
send faster runners across a longer floor. A busy room or a blocked
route leaves the menu open with a reason. A wrapped present on the floor
can block the run, too. Plants keep growing and other
objects keep moving. A sheep that misses can back up for one more attempt.
If the route becomes unsafe, no more sheep enter. Everyone brakes on
the ground. A sheep already in flight can still earn its point before
the flock fades out.

To paint the flock, open [Art Studio → Sheep](clock-bird-studio.md#sheep).
To inspect a visit from the command line, run these from an idle Clock.

```sh
spacewars-cli clock trigger counting-sheep --json
spacewars-cli clock wait --event counting-sheep --phase running --min-phase-tick 420 --json
spacewars-cli clock state --json
```

The `counting_sheep` object includes the direction, fence height,
`admitted`, `crossed`, `exited` and the motion of each sheep. The final
sample keeps the ending (`completed`, `blocked`, `timed-out` or `cancelled`)
until another flock arrives or Clock restarts. Check the live event ID
and kind to tell whether a flock is still on screen. The event list
reports `blocked_by_sheep` for a conflict and `blocked_by_arena` if the
course does not fit.

#### Checking a flock

Run `cargo test --locked --profile ci -p scenario-clock --lib events::sheep`
for the physics and timing checks. The clear course tests run in both
directions with every font at 800×480, 1024×768, 480×800 and 16:9.
To replay a lineup, start a fresh Clock at 800×480 with automatic events
off and trigger Counting Sheep first. With seed 57 the first and last
crossings were at ticks 378 and 1389. Seed 26 shows the nap, and seed
8 shows the peek. All three visits released the fence and the last
claim at tick 1800. The falling obstacle test compares the same room
with and without sheep, interrupting both before and after a takeoff.

On the Linux workstation, 100 consecutive visits starting with seed 4242
gave 600 crossings. At most four sheep, one fence and the ordinary floor
shared the arena at once. Every visit released its bodies and its claim.
The software and OpenGL client checks used Xvfb at the three pixel sizes
above. OpenGL used Mesa llvmpipe. Physical Pi 4 and Pi 5 checks remain open.

### Game of Life

Pause Clock and choose **Events → Game of Life** to try it in a quiet room.
For a particular performance, go to **Settings → Events → Room → Game of Life**,
step left or right to a name, then press **Play**. The setting takes effect
at the next visit. Off stops automatic selection and keeps the last choice
available for a manual preview. **Next Event** ends Life and returns to Clock.

The large digits, the colon and visible garden break into small square cells.
Watch for the first growth around the edges of the numbers. New cells flash
gold as the pattern evolves. In a rewind they flash violet as the same
generations play back, all the way to the original reading. **Look → Afterglow**
keeps the **current** time visible throughout.

If the time still reads 12:34, the four digits settle into place together.
At 12:35 the first three digits settle in 700 ms, then the 4 becomes a 5.
At an hour change the moving digits follow one another from right to left,
140 ms apart. Each place loses its Afterglow as it becomes solid. A clock
correction during the return changes the destination without starting over.

![The first three digits have settled. The last 4 is still made of cells, with Embers showing the new 5 behind it.](screenshots/clock/life-minute.png)

| Performance | Starting cells per digit square, before thinning | Generations per second | Longest visit | Random draw |
| --- | --- | --- | --- | --- |
| Bloom | 3 × 3 | 10 | 30 s | 35% |
| Quick | 2 × 2 | 15 | 16 s | 25% |
| Rewind | 4 × 4 | 10 | 30 s | 35% |
| Long rewind | 4 × 4 | 10 | 52 s | 5% |

**Random** picks once per visit. All four include two seconds to enter and
two seconds to reform. Bloom and Quick dissolve directly into the new face.
Rewind allows 183 forward generations and Long rewind allows 348. Playback
starts at 30 generations per second and slows over the last seven generations.
In the last second of playback the original digits fill in from the edges
toward the colon and hold briefly.

At each ordinary Calm or Demo deadline, Clock looks at the performance Life
would play. If the next minute falls within three seconds of the planned
start of reverse playback, eligible Life gets three times its usual weight
in the event draw. This favors starts at seconds 37–42 for Rewind and 21–26
for Long rewind. Clock keeps the usual deadlines, cooldowns and repeat rules.
The table gives the preset draw before this timing preference. A board that
settles early can still finish before the minute changes. Manual previews
start immediately when the room is free.

The board fits between the rails, canopy and floor, with at most 160 cells
on either axis. Clock samples the active font and the shapes it draws for
soil, moss, shoots, evergreen wood, foliage and loose objects. A seeded draw
leaves small holes in the opening picture. No more cells are planted after
that. Each generation follows Conway's rules. A live cell survives with two
or three live neighbors, and an empty cell with exactly three becomes alive.
Cells beyond the edge are dead. An empty board ends evolution immediately.
A still board or a loop up to eight generations long ends it after two
complete repeats. Moving patterns can keep going.

Life waits for a known time, a closed ceiling and a room clear of visitors,
players and other events. The room stays suspended throughout the visit.
Objects keep their identities and velocities, and the garden spends no
water or growth time. Opening the menu pauses Life too. On return the
usual surface rules apply once to the latest reading, including any font
or format change. If Clock loses the time, it returns to dashes. A resize
ends the performance and uses the usual room remap.

From an idle Clock, run `spacewars-cli clock trigger life`. During the
visit, `spacewars-cli clock state --json` reports the current reading,
`phase` and `phase_tick`. The `life` object reports the chosen preset, seed,
grid, digit and scenery counts, active ticks and limit, generation, live
population and reason evolution ended. During playback, `generation_ticks`
tracks the slowing pace. The object disappears when the room resumes.
The event catalog reports `blocked_by_life` for a conflict with this visit.
Use `spacewars-cli clock wait --event life --phase evolving` to catch the first
generations. On a rewind, `--phase rewinding --timeout 45s` waits for playback.

### Tanks

Clock hosts Scorched Earth's duel in its own physics world. It clips the
[shared tank drawing](scorched-earth.md#sprung-wheel-comparison) to the room
as each tank beams in and out. A rebuilt tank shows patches of dirt between
its wheels and turret.

Enable **Tanks** in scenario settings or the pause menu's Settings.
Press **Play** there or run `spacewars-cli clock trigger tanks`.
The event participates in Calm and Demo's
ordinary periodic selection. Off permits manual requests only. Completion and
cancellation start its 120-second reuse delay and the ordinary two-second event
cooldown; deliberate previews may bypass reuse delays.

The hills span the entire inner clock width, with a cell size independent of
that width. The tanks are their own size on every display, at the camera's
scale of a digit block to 4 m. Scorched Earth's hills crest at most 12.1 m over
the floor, and Tanks needs them wholly under its field's top, 0.85 m
under the face's underside. The face's underside stands 25 m over the floor on
the cabinet, 16.4 m on the HyperPixel, 14.2 m at 16:9 and 77.5 m in portrait. A
display wider than about 1.86:1, such as 2:1 or 4:1, has no Tanks, nor does one
whose room is taller than 640 m, as at 1:4. The
battlefield is drawn behind the face, up to the canopy. Standing digit cells,
the colon, and AM/PM are physical solids ([#909](https://github.com/aortez/space-wars/issues/909)):
they block tanks, shells, loose cells, wreck pieces, and spacelings alike. Entry
and departure beams stay strictly below the standing clock face (including
AM/PM pixels on 12-hour displays), preferring
40 m either side of the middle (half the middle of the CPUs' range) and shifting
if the frame, AM/PM, a current resident, or a high hill crest stands in the way. Because
transport never threads through the digits, reading or font changes do not
restart or abort `beam-down`. Terrain and below-face lanes are checked
against current resident shapes before insertion; if none fits, admission leaves
the current scene intact. Tanks excludes Duck, Crow and Spider in both directions,
including controlled ducks. A spaceling an earlier fight left stranded does not
keep it out: the lanes and the hills' place need not be clear of it, and its
beam lifts it out as the hills rise ([Stranded spaceling](#stranded-spaceling)).
Its terrain
reservation is separate from the existing visitor combinations; inspection
reports the capacity for the current composition. Residents keep their bodies
and world, and cleanup removes only identities in the Tanks namespace.

The surveys and pictures in this section and under
[Stranded spaceling](#stranded-spaceling) predate the tanks' one size on every
display ([#894](https://github.com/aortez/space-wars/issues/894)), when the
HyperPixel's tanks were five-eighths of their size now, 16:9's a little over
half of it, and 4:1 had Tanks. The tests that take the pictures now catch some
of their moments at
other seeds and walks.

Each fight's seed sends in two of Scorched Earth's CPUs: Plotting against
itself, or against Learning on either side
([Plotted aim](scorched-earth.md#plotted-aim)). Every three seeds, the other
side fires first. Each side dodges the next shell after a hit in half the
fights, as Plotting + dodge or Learning + dodge, and moves after hits in the
rest, as Plotting + move or Learning + move
([CPU dodging](scorched-earth.md#cpu-dodging)). Every 24 seeds, each pairing
opens from either side with neither tank, either one or both dodging. The CPUs
hold 72–88 units apart, where Scorched Earth's own range is 18–32: a learning
CPU's 50° arc rises about 0.3 of the range, and on the cabinet the face starts
about 16 units over the hills, so closer arcs pass under it. On the HyperPixel
it starts about 7 units over them, and at 16:9 about 5. Fire is held while the
tanks drive to that range, for at most 12 s. The face stops shells. One
fixed body holds a box for every lit digit cell, both colon cells, even while
the colon blinks off, and each AM/PM pixel, and the body is rebuilt when the
reading changes or a cell comes loose. A shell is a ray each tick, so it
bursts on the first box it meets, and a plotting tank's trial shells find the
arcs that pass the face. Standing boxes are full physical solids: ordinary
tank driving, loose dirt, spacelings, and gentle nudges are blocked by them.
Shells and their bursts are drawn in front of the
face, up to the canopy, and a shell flies on until it leaves the frame.

A shell that bursts on the face knocks loose the lit digit cells within 1.2
grid units of the burst: the cell it struck and those beside the spot. A hard
physical impact above 180 t·m/s (such as a fast ramming or blast-flung tank,
heavy wreck piece, or high-falling block) also knocks the struck standing digit
cell loose. On a minute or reading change, any newly-lit digit cell that would
overlap a live dynamic actor immediately breaks free as a dynamic block (passing
through that actor until clear) instead of spawning a static collider inside it.
The colon and the AM/PM letters stop shells and actors alike, and never come
loose. A digit gives up a cell to a burst or ram only while every lit segment
the cell is in keeps at least half its cells, and at most 12 cells lie loose at
once, so the face still reads. Where a cell came loose the face draws a dim
cell and holds no box, so later shells and actors pass through the hole, and a
plotting tank's trial shells can find it.

**Fallen cells** ([#712](https://github.com/aortez/space-wars/issues/712))
are solid. A 3.2 m square block of rock, one metre deep, weighs 25.6 tonnes.
It can roll downhill, support a wheel, hurt a tank's armor on landing
or shelter it from a shot. A tank can roll clear or get
[crushed against the hill](scorched-earth.md#crushing). Watch the
creases form under the turret when the frame takes a load it can only
just survive. A trial shot and a fired one see the same moving
square at the time of each trace. The burst sees its inscribed circle.
Each piece in reach gets a push out of its own share of the burst.
Only a direct hit adds the work left after that push to the crack. The dark
line starts at the first strike and grows with that work. At a third of the
shared cannon's payload the cell breaks into four squares of 6.4 tonnes
each. How many hits that takes depends on where they land. A quarter
can crack in turn. Its cut is half as long, so half as much work breaks
it into four chips of 1.6 tonnes each. A chip can still stop a shot and
strike a tank. It stays in one piece.

A hard landing can chip the hill. The
[hosted duel](scorched-earth.md#host-owned-duel) prices the contact once.
Only the ground's share can loosen dirt, in one small patch at the contact.
The block can then displace those grains and the bank can slump. A resting
block doesn't keep digging. The Tanks event has dry hills. A separate test
puts a released cell into a full pool with Rain's buoyancy forces and checks
that it sinks.

Up to 12 missing cells can occupy 192 bodies if all their quarters split.
A block that falls out of view stops there. At each split, one piece
carries the original surface and the other three get surfaces of their
own. With the reading unchanged, the piece with the original surface
grows back to a whole cell as the others merge away. A damaged
digit re-forms when its reading changes. Once the result is latched the
loose cells fly home over 1.5 s. A crush keeps the blocks in play for
the first second after the frame gives way so they can press the wreck
into the dirt. That second can overlap the last shot's flight.
Cells that a winner's parting shell knocks loose lie for a second after it
lands, then fly home the same way. Both follow Exploding digits' return: each
cell starts from where it lies or stands, and none appears in its place. A
fight cut short, by a resize or a cancel, gives the face back the cells that
still stand and retires the loose ones `interrupted`, as any event cut short
does.

| Phase | Maximum time | Behavior |
| --- | --- | --- |
| `raising` | 2 s | Physical hills rise from beneath the floor. |
| `beam-down` | 2 s | Tanks materialize and descend strictly below the standing clock face to supported hill positions; reading/font changes do not interrupt transport. |
| `settling` | 2 s | Both hulls must actually be upright and supported before driving or firing. Failure withdraws the hills. |
| `fighting` | 60 s, or 20 s for a sudden death | Fire is held while the tanks drive to their range, for at most 12 s, except in a sudden death. Then shared CPU driving and dodging, swept shells that burst on the lit face and knock cells loose, craters, loose dirt and weak-bank collapse. |
| `finishing-shots` | 10 s | Driving and firing stop. A crushed tank comes apart immediately. Its last shot still counts. |
| `blowing-up` | 3 s | Other losers break up. Each piece turns to dirt where it comes to rest. |
| `aftermath` | 6 s, 8 s with a stowaway or a surrender, 10 s with a parting shot, or 12 s with a rebuild | A spaceling that got out finds its feet, then waves for the rescue beam, runs to the winner and climbs onto its roof, raises a white flag and is drawn to the winner's side, dodges the winner's parting shot and flees out of view, or rebuilds its tank from the tank's dirt and climbs in, and the fight reopens for a sudden death. One that will be left stranded waves as for the rescue beam. Skipped when none got out, or once each is ready to leave. |
| `beam-up` | 2 s | Surviving winners depart with a stowaway on the roof or a spaceling that surrendered beside them, and a beam lifts out each other spaceling still in view, but for one left stranded, which stands where it is. |
| `withdrawing` | 3 s | The remaining owned battlefield moves below the frame and is removed. A spaceling left stranded lifts off it on its jetpack, the clock's visitor from then on. |

One living tank wins. If both remain alive at timeout, higher health wins and
exact equality is a draw; if neither survives, neither wins. A living timeout
loser blows up too. A sudden death, below, ends the same way.

The tanks' contacts charge their armor as a standalone duel's do
([Scorched Earth](scorched-earth.md#armor-and-contacts)): the event turns
contact capture on in the arena's world before the duel moves in. On the
hills' rock a sprung tank's ordinary landings and driving cost nothing.
Before loose cells joined the fight, in 48 fights,
24 seeds each at 16:9 and 4:3, the tanks' 4,487 impacts cost none of them
anything, the fastest at 6.6 u/s in the duel's units, and 17 went unpriced
([qualification](design/material-qualification.md#clocks-tanks-event)).
The standing face is bound as shielded rock so tank armor and frames absorb
their share of impacts against it; the wrecks' pieces and the spacelings have no
region, so the tanks' contacts with them are not priced.

On the workstation, 48 fights at a fixed 23:59:58 (seeds 0–11 at 4:3,
5:3, 16:9 and 3:5) knocked loose 111 cells. They and their pieces stopped
83 later shots. Of 122 new contacts with tanks, all were priced and 34
took armor. Three fights went to time, up from none with the old scenery
rule. All 48 paired outcomes matched, including seven fights in which
neither tank survived. The original Pi measurements below cover contact
capture before this change. Timing the extra bodies on a Pi remains open.

Extending the same check to seeds 0–59 gave 240 fights. Letting quarters
break reduced the number that went to time from 19 to 16. With the shared
frame, 19 fights left creases and eight of those ended in a crush.
The other 232 fights kept their results, shots and final health.
Two winners changed, both at 16:9, on seeds 20 and 35. Thirteen fights
went to time and total shots fell from 2,515 to 2,465. These checks ran on
the workstation. Pi timing for compression is still open.

To see the pieces in play, use seed 2 at 5:3, 24-hour time fixed at
23:59:58 and automatic events off. Preview Tanks. Two cells break apart
at ticks 1,633 and 2,254. A quarter breaks into chips at tick 2,858.
A falling cell hits the left tank at tick 3,237, costing it 4.1 health.
The frame has 12% left. A second cell finishes the job at tick 3,462.
The pieces start home at tick 3,522.

For a shorter example use seed 20 at 16:9. A block catches the right
tank against the ground at tick 679. Its armor holds. The frame fails
one tick later. The tank's last round is still in flight and the result
waits until tick 760.

On the Pi (`sw-picade`, kiosk running, load 2 to 3), over 12 fights at each
shape, capture and pricing add about 0.1 ms to Clock's step in a fight, 5%:
2.17 to 2.29 ms at 16:9 and 1.94 to 2.04 ms at 4:3. Capture is most of
that. On the workstation, with other jobs loading it, they add 3 to 6%. A
world that outlives the fight keeps capturing, with nothing bound.

A crush leaves cold metal. Four plates fill the space the original chassis
occupied. They inherit the motion at their centres and the hull's spin.
The two wheels come off their springs. The falling block, ground and
other bodies move the pieces from there. A crush adds no launch, fire
or smoke. Each piece returns four of the tank's 24 dirt cells. The upper
middle plate supplies the turret's share if a spaceling rebuilds the tank.

Other losers in view blow apart where they stand. A flash and a fireball burst
from its hull, and the blast throws its turret up, spinning, its wheels off
their springs and away to either side, and its hull, torn across in two or
three pieces, up and outward. Each piece is a body of its own that lands on
the hills, the dirt and the floor, and can strike the winner or a loose
digit cell. The pieces pass through one another and meet the standing face,
where a hard impact can knock a digit cell loose.
Each burning piece cools from
white-hot through orange and red to char over 1.5 s, trailing smoke, while a
plume rises from the wreck, leaning with the wind, and spreads and thins over
about 4.5 s. Once a piece has cooled and lain still for a quarter of a second,
it turns into its share of the tank's dirt where it lies: four cells for the
turret and for each wheel, and four or six for each piece of hull, in a block
square to the piece and raised clear of what it lies on. The blow-up ends once
every piece is dirt, and at most 3 s after the blast; a piece still moving
then turns to dirt where it is, and the dirt keeps its speed. A piece that
leaves the view retires there, and its share of the dirt with it, as an
already off-screen loser retires without bringing its pile back into view.
The arena keeps room for six pieces a loser, in 14 colliders for both.

One loser in five gets its spaceling out. Each side rolls once as the fight
starts, from the fight's seed but in a stream of its own, so neither the
pairing, the dodgers nor the fight moves a roll. Half of those that get out
are thrown clear, and half ride out in an escape pod. The spaceling is the
physics crate's, Spacewars' pilot, a little under a third of a tank's height,
in its team's color with a dark visor, and it leaves from the turret toward the middle of
the view:

- Thrown clear, it tumbles up and away, spinning faster than it can keep its
  feet, lands knocked down, and gets up as the physics crate's spaceling
  does. Where the wreck's dirt lands on it and leaves no room to get up, it
  crawls out from under, one way and then the other.
- In a pod, it arcs out like a shell, trailing smoke, and lands on the pod's
  weighted base or tips over. Once the pod has lain still for 0.4 s, or 2.5 s
  after the blast if it is still moving, its hatch swings open and the
  spaceling climbs out over the side it faces. The empty pod stays where it
  lies until the hills withdraw, and goes with them.

Each spaceling draws how it leaves as it gets out, evenly from the endings
that fit the fight, by a roll from a third stream of its own. The rescue beam
always fits. Stowing away, surrendering, the parting shot and the rebuild need
the winner in view. Being left stranded needs room on the clock, which holds
one stranded spaceling at a time. An earlier fight's has gone in its beam
before a fight's own hills are up, so there is room unless the fight's other
spaceling has drawn the same. With a winner in view, then, each of the six
comes one time in six, and a fight that leaves none, in a draw or with no tank
standing, gives a spaceling the rescue beam or leaves it stranded, half and
half. The roll picks among the rescue beam and the endings that need the
winner, and how far into its pick it falls says whether the spaceling is left
stranded instead, so a roll that draws another ending draws the same one with
no room on the clock.

- **Rescue beam.** Once up, the spaceling looks the other way, then back, and
  waves. In the beam-up, a narrow beam in its team's color comes down on it
  over half a second and lifts it out beside the winner's.
- **Stowaway.** Once up, the spaceling looks toward the winner for half a
  second, then runs to it at three times its walk, jumping the steps on its
  way, and slows as it comes up to it. It climbs onto the winner's roof, over
  the turret if it came up on the barrel's side, and sits behind the turret,
  facing it. Half a second later the winner may leave, and the spaceling
  rides out on the hull through the winner's beam-up. At a run every bump in
  the dirt knocks it about, so a running spaceling rights itself faster, and
  only a knock three times as hard as one that fells a walker knocks it down.
- **Surrender.** Once up, the spaceling looks around, then turns to the
  winner and raises a small white flag, and the winner's turret turns onto
  it, over the top, at 2 radians a second. Once its flag has been up for a
  second and the turret is on it, a narrow beam in the winner's color comes
  down on it over half a second, then draws it over 1.5 s to the winner's
  side, its flag still up and the turret following it. The beam lifts it in
  an arc 1.5 units over the straight way, where its head stays under the
  field's top, and higher where its feet must clear the hills and the dirt
  between: the least concave lift over all of it, so it sweeps
  over the hills no higher than they need. It looks again each tick, should
  the winner still be rolling.
  In the beam-up, the winner's beam widens to take it, and it rises beside
  the winner.
- **Parting shot.** Once up, the spaceling looks one way and the other, then
  faces the winner. The winner plots a shot at where it stands, casting a
  plotting CPU's trial arcs over about a third of a second
  ([Plotted aim](scorched-earth.md#plotted-aim)), while its turret turns onto
  the spaceling, then onto the arc it chose, at a turret's pace. Once the
  barrel lies along that arc, the winner fires one last shell. A quarter of a
  second later the spaceling sees it coming and traces where it will burst,
  passing through itself, as a dodging CPU's trace passes through its own hull.
  Standing within 6 units of the burst, a unit beyond the 5 a burst reaches, it
  runs clear at three times its walk, away from the winner, the way it will
  flee, past the burst if the burst lies that way, or toward the winner when
  that way is blocked, until it stands 6 units from it or makes no headway for
  a third of a second. It stops within about a unit on the ground, but without
  its jetpack it cannot brake in the air, so a spaceling bounding over the dirt
  flies on until it comes down. The shell digs its crater and throws the dirt
  as any shell does, and the face stops it as it stops any. Its blast throws
  the spacelings and the pods too, and knocks a spaceling within about 6.7
  units of it off its feet; the spaceling gets up. A quarter of a second after
  the shell lands, the spaceling flees away from the winner and out of view:
  off the side of the battlefield at a run, if its way there is clear and the
  side lies within 2.5 s at a run. Otherwise it checks for a clear climb
  with enough time and charge to reach the side or the canopy. It jumps,
  holds lift and steers away from the winner. A collision can interrupt
  the escape. When flight is out of reach it can still take a longer run
  if there is time, or wave for the beam.
- **Rebuild.** Once up, the spaceling looks one way and the other until every
  piece of its tank has turned to dirt. The tank will stand again in the
  middle of its dirt across, far enough inside the battlefield's sides to
  leave its spaceling room, on the ground there, raised as little as it must
  be, and at most 1.5 units, to clear all but the dirt and the spaceling. The
  spaceling runs back as a stowaway runs, to stand half a unit clear of where
  the wheels will be, on the side it comes from, or up to 3 units farther
  out, where the dirt lies, so no cell crawls out from under it. Once it has
  landed within half a unit of there, facing the tank's place, the dirt sets
  off home, the reverse of the blow-up: cell by cell, the wheels' first, then
  the hull's and the turret's last, each rising over a low arc that clears
  the hills and the dirt between, and the last is home 4 s later. A crawling
  cell passes everything. Then the cells are the tank again, upright where
  they stood, battered, with a quarter of its armor, in puffs of dust, and
  the spaceling climbs up its side, onto the turret and down through the
  hatch over 0.8 s, pushing nothing.

  Once the spaceling is in, the fight reopens for a sudden death. The first
  result stands no longer, the face's cells can come loose again, and both
  tanks drive and fire, the winner with the armor it has left. The first tank
  destroyed loses and blows up as any loser does, a rebuilt tank into the
  same 24 cells of dirt, and no spaceling gets out of it. After 20 s, once
  the shells in the air have landed, the tank with more armor left wins, and
  the other blows up; if neither survives, neither wins. A fight has one
  rebuild at most.

  One time in two, by a roll of the fight's seed, the winner sees the
  spaceling set off back to its dirt. With its hull leaning no more than 60°
  and at least 14 units from where the tank will stand, it turns onto that
  place and plots a shot there, as it does a parting shot. A quarter of a
  second after the dirt sets off, once its barrel lies along the arc it
  chose, it fires, if its shell will land at least a quarter of a second
  before the last cell is home, and otherwise it holds its fire. A shell that
  bursts within the 5 units a burst reaches of the tank's place before then
  scatters the dirt: every cell falls where it is, dirt again, for the burst
  to throw. A winner that does not see the spaceling go back sees the tank
  only once it stands.
- **Stranded.** Once up, the spaceling looks the other way, then back, and
  waves, as one that drew the rescue beam does. In the beam-up no beam comes
  down on it: it turns to the winner and stands where it is as the winner
  goes up. As the hills begin to withdraw it is the fight's no longer. Its
  jetpack lifts it off them onto a digit, and it stays on the clock for a
  while ([Stranded spaceling](#stranded-spaceling)).

The rescue beam is every ending's fallback. A stowaway with no way to the
winner, past a drop deeper than it lands from on its feet, a step higher than
it jumps or something in its way, waves for the rescue beam where it stands.
So does one without the time to reach the winner and climb on, and one that
makes no headway for 1.5 s. A spaceling that surrenders waves for it too when
there is no time left to draw it in. The winner takes no parting shot at a
spaceling within 14 units of its middle, where the burst could reach it, nor
with its hull leaning more than 60°, off its wheels, or out of view, nor when
no arc reaches the spaceling or no time is left for the shell's flight and the
spaceling's escape, and the spaceling waves for the rescue beam where it
stands. After the shot, so does a spaceling with no way out, one with no time
left to get away, and one that makes no headway for 1.5 s on its run. A
spaceling that drew the rebuild waves for it when some of its tank's dirt
left the view, when there is no place for the tank to stand or no way to the
dirt, when there is no time left to run there, see the dirt crawl home and
climb in, when it makes no headway for 1.5 s on its way, and when the winner's
shell scatters the dirt. The hills leave behind only a spaceling on its feet:
one that drew no beam and is not up and waving when the beam-up begins is out
of time, and its beam lifts it out as it lies.

The `aftermath` phase waits until every spaceling is ready to leave: it has
waved for a second, sat on the winner's roof for half a second, been drawn to
the winner's side or fled out of view. It waits at most 6 s after the blow-up,
8 s when a spaceling drew a stowaway or a surrender, 10 s when one drew a
parting shot, or 12 s when one drew the rebuild; a fight without one skips it.
A spaceling climbing into its rebuilt tank ends it, as the fight reopens. A
spaceling still down when the aftermath runs out is lifted out as it lies, a
pod still sealed would be lifted out whole, and dirt still crawling home falls
where it is. A spaceling, or a pod with its spaceling still in it, that
leaves the view retires there, and nothing waits for it. The spacelings and
pods meet the hills, the dirt, the floor, the standing face and the winner, and
pass the pieces and one another. The pilot keeps those contacts on the jetpack.
Climbing aboard and the beam move it with the winner. The arena keeps
four bodies and four colliders for the two pilots and their pods.

Started with `--seed 1003`, Clock's first event, if it is Tanks, throws its
loser's spaceling clear whichever tank loses, and it waits for the rescue
beam. Started with `--seed 2610`, the spaceling gets out in a pod and waits
for the rescue beam; with `--seed 455`, it is thrown clear and stows away;
with `--seed 1774`, it is thrown clear and surrenders; with `--seed 18182`,
it is thrown clear and the winner takes a parting shot at it; and with
`--seed 9715`, it is thrown clear and left stranded. Both sides of those
fights roll the same way. With `--seed 18495`, the left tank's spaceling is
thrown clear and rebuilds its tank, and the winner does not see it go back;
the right tank's would not get out.

Each loser has an authored conversion of 24 half-unit cells: six native
area/mass units at dirt density one, scaled by the square of placement scale.
This is a declared material substitution, not conservation of metal hull
mass. Inspection records the removed hull mass and emitted dirt area
separately from the hill's conserved material balance. The two conversions
reserve 48 of the existing 192 grain slots before combat, leaving 144 for
battle debris.

A local survey of the blow-up fought 120 seeds at each of 4:3, 5:3, 16:9,
portrait (0.6) and 4:1, and found:

- No piece stuck, and none was left when the hills withdrew. At every shape
  but portrait, each loser's 24 cells all became dirt. In portrait, where the
  tanks stand close to the sides, 45 of 681 pieces flew off a side, in 22 of
  107 fights, and took 174 of 2,976 cells with them. In 12 more portrait
  fights, the loser had already left the view when the result was latched,
  so nothing blew up.
- The blow-up lasted a median of 2.6 s at 4:1, 2.7 s at 4:3, 2.85 s in
  portrait, 2.9 s at 5:3 and 2.95 s at 16:9. A piece that comes to rest turns
  to dirt a median of 1.8–1.9 s after the blast, but a wheel often rolls on:
  16–58 of the fights at each shape ran to the 3 s cap, and the pieces still
  whole then were moving at a median of 0.5–1.0 units/s.
- The turret rose a median of 4.6–6.0 units above the blast, and at most 9.3;
  the other pieces rose a median of 1.2–1.3. No piece came within 5.7 units
  of the face, and no fire within 8.6.
- On the development workstation, five fights at a time, a tick while
  blowing up took a median of 0.11–0.23 ms, with a 99th percentile of
  0.16–0.32 ms, against 0.9–1.8 ms for fighting.

On sw-picade-2, a Pi 4 Picade at 1024×768 with the raster renderer at scale
1, the same eight seeds were fought once with losers that blow up and once
with losers that crumble, at different readings, tracing the 4 s from each
result. Loop CPU averaged 11.4 ms with the blow-up against 11.1 ms, with a
95th percentile of 12.6 ms against 12.7 ms and a slowest loop of 16.0 ms
against 16.9 ms. No loop ran over 16.7 ms, against one, and no display
refresh was skipped either way.

A local survey of the spacelings fought 60 seeds at each of the same five
shapes with every loser's spaceling thrown clear, the same 60 with every one
in a pod, and 120 seeds with the rolls as they fall:

- All 324 thrown spacelings and all 324 in pods got up, waved and were
  beamed up. None left the view, and none was still down when the aftermath
  ran out. Thrown, a spaceling stood a median of 1.9–2.1 s after the blast,
  and at most 4.7 s, after a median of one request to get up and at most
  five. From a pod, it stood a median of 3.1–3.4 s after the blast, and at
  most 4.7 s.
- The pods opened a median of 1.9–2.1 s after the blast; 60 of the 324 were
  still moving at 2.5 s and opened then. 44 had tipped more than 45° when
  they opened, 32 of them onto their side or further and 4 upside down, and
  each spaceling still climbed out.
- The aftermath lasted a median of 1.0–1.6 s with a thrown spaceling and
  2.3–2.8 s with a pod, and at most 4.2 s. The longest visit took 76.4 s.
- With the rolls as they fall, 105 of the 641 losers in view, 16%, got
  their spacelings out, 54 in pods and 51 thrown. The five shapes fought the
  same 120 seeds, which rolled alike at each; over 240,000 seeds, the roll
  gives one in five for each side, at every pairing and dodger.
- No spaceling or pod came within 11.5 units of the face.
- On the development workstation, five fights at a time, a tick while
  blowing up or in the aftermath took a median of 0.13–0.24 ms, with a 99th
  percentile of 0.22–0.40 ms.

On sw-picade-2, at 1024×768 with the raster renderer at scale 1, the same
eight seeds were fought twice, at different readings: once with a build that
sent every loser's spaceling out, nine in all, four thrown and five in pods,
and once with losers that only blow up. Each fight was traced for the 4 s from
the blast and the 4 s after. In the 4 s from the blast, loop CPU averaged 11.5
ms with the spacelings against 11.7 ms, with a 99th percentile of 13.4 ms
against 13.8 ms and a slowest loop of 16.4 ms against 16.0 ms. In the next 4
s, as the spacelings waved and were beamed up, it averaged 9.7 ms, with a
slowest loop of 14.5 ms, against 7.5 ms while the hills withdrew and the event
ended. No loop ran over 16.7 ms, and no display refresh was skipped either
way.

A local survey of the endings fought 24 seeds at each of the same five
shapes for each ending, once with every loser's spaceling thrown clear and
once with every one in a pod, each spaceling with a winner in view drawing
that ending, and 300 seeds at each shape with the rolls as they fall:

- Of 112 thrown stowaways, 106 rode out on the winner's roof. Three found no
  way to the winner, all in portrait, and three were out of time. Of 112 from
  pods, which stand later, 101 rode out; three found no way and eight were
  out of time. A stowaway set out a median of 67 units from the winner and
  at most 85, ran for a median of 5.1 s and at most 7.1 s, jumped on 129 of
  the 207 runs that reached the winner, and reached it a median of 7.8 s
  after the blast when thrown and 8.8 s from a pod, and at most 10.1 s.
- All 224 spacelings that surrendered were drawn to the winner's side with
  its turret on them. The winner's beam came down on them a median of 4.5 s
  after the blast when thrown and 5.7 s from a pod, and at most 7.1 s.
- All 256 that drew the rescue beam were beamed up, among them both
  spacelings of each fight that left no winner.
- The aftermath lasted a median of 1.4 s with a thrown spaceling waiting for
  the rescue beam and 2.5 s with one from a pod, and at most 3.9 s. With a
  surrender it lasted 3.8 s and 4.8 s, and at most 6.3 s; with a stowaway,
  5.9 s and 7.0 s, and seven fights ran to the 8 s limit, each stowaway
  already on the winner's roof.
- With the rolls as they fall, 239 spacelings got out in the 1,500 fights,
  135 in pods and 104 thrown. The 40 without a winner in view all took the
  rescue beam. Of the 199 with one, 70 drew the rescue beam, 67 stowed away
  and 62 surrendered. Of the stowaways, 61 rode out, two pods in portrait
  found no way and four pods were out of time. Of the surrenders, 61 were
  drawn in; in the other fight, the winner slid out of view after the
  blast, and the spaceling waved for the rescue beam.
- Every fight came back to idle with nothing left behind, and the longest
  visit took 80.9 s.
- On the development workstation, five fights at a time, a tick while
  blowing up or in the aftermath took a median of 0.15–0.35 ms, with a 99th
  percentile of 0.25–0.55 ms, about the same for each ending. The tick a
  stowaway sets out on, which looks over its whole way to the winner, took
  a median of 0.44 ms, 0.23 ms over its fight's median tick. The tick a
  surrender is taken on, which looks over the hills between, took a median
  of 0.39 ms, 0.17 ms over.

On sw-picade-2, at 1024×768 with the raster renderer at scale 1, the same
eight seeds were fought with a build that sent every loser's spaceling out,
once with every spaceling waiting for the rescue beam and once with four
stowing away and four surrendering, two of each thrown and two from pods.
Each fight was traced for 4 s from the blast and for 4 s from 5.2 s and from
10.5 s after it. From the blast, loop CPU averaged 11.7 ms with the new
endings against 11.6 ms, with a 99th percentile of 13.8 ms against 13.5 ms
and a slowest loop of 16.3 ms against 16.0 ms. From 5.2 s it averaged 11.3
ms against 9.8 ms, and from 10.5 s 8.4 ms against 6.1 ms: the stowaways were
still running or riding out and the spacelings that surrendered were being
drawn in or taken up, while those waiting for the rescue beam had been
beamed up. One loop, 0.2 s into a beam-up that took a spaceling that had
surrendered, took 17.5 ms, the extra time spent drawing. No other loop after
the blast ran over 16.7 ms, and no display refresh was skipped either way.
Traced again with the host's step timed, from 1.6 s to 5.6 s after the
blast, loop CPU averaged 11.7 ms either way, with a slowest loop of 16.3 ms
against 16.6 ms. Where the once-a-second state placed each stowaway's
set-out, the slowest step took 1.5–2.0 ms, 0.5–0.9 ms over its fight's
median step, and where it placed each thrown spaceling's take, 1.6 and 1.9
ms, 0.8 ms over; the two from pods were taken after that trace.
In both runs with the new endings, one of the two stowaways from pods ran out
of time on its way and was beamed up.

A local survey of the parting shot fought 24 seeds at each of the same five
shapes, once with every loser's spaceling thrown clear and once with every one
in a pod, each spaceling with a winner in view drawing the parting shot, and
300 seeds at each shape with the rolls as they fall:

- Of 112 thrown spacelings that drew it, 110 fled out of view: 36 at a run, 71
  on a jetpack hop and three off the side in portrait while still dodging. Of
  the other two, one faced a winner lying on its side in portrait, which took
  no shot, and one at 4:1 got up too late for one. Of 112 from pods, 110 fled:
  33 at a run, 75 on a hop and two while dodging. One faced a winner upside
  down in portrait, and one at 16:9 found no way out after the shot. At 4:3, 38
  of the 44 that fled ran; at 5:3, 16:9 and 4:1, all but two hopped, the side
  lying more than 2.5 s off at a run.
- The winner began to turn onto the spaceling a median of 2.6 s after the blast
  when it was thrown and 3.8 s when it came from a pod, and fired a median of
  3.1 s and 4.3 s after the blast, and at most 5.9 s. The shell landed a median
  of 5.6 s and 6.7 s after it, and at most 8.8 s, and the spaceling left the
  view a median of 7.7 s and 9.0 s after it, and at most 11.3 s.
- None of the 222 shots burst on the face, and none hurt the winner. All but
  one of the spacelings set off to dodge, planning a run of a median of 6.5
  units when thrown and 6.2 from a pod, and at most 8.1. When the shell landed,
  a spaceling stood a median of 14.6 units from its burst when thrown and 12.0
  from a pod, most having flown on through the air. One, at 16:9, stood 4.5
  units from it: it had hopped into a dip, run against its far side and stopped
  a third of a second later, as it hopped out. The bursts knocked 28 spacelings
  off their feet, and each got up.
- The aftermath lasted a median of 5.1 s with a thrown spaceling and 6.2 s with
  one from a pod, and at most 8.5 s of its 10 s. The longest visit took 80.8 s.
- With the rolls as they fall, the same 239 spacelings got out in the 1,500
  fights, and the 40 without a winner in view all took the rescue beam. Of the
  199 with one, 62 drew the rescue beam, 42 stowed away, 37 surrendered and 58
  drew a parting shot. Of those 58, 56 fled, 17 at a run and 39 on a hop, and
  two from pods had no shot: one winner lay upside down in portrait, and the
  other had left the view at 4:3. The shells burst a median of 11.2 units from
  their spacelings, and at least 6.0, and knocked five over. Of the stowaways,
  37 rode out; three in portrait found no way and two pods were out of time.
  All 37 surrenders were drawn in. Every fight came back to idle with nothing
  left behind; the longest visit took 80.9 s, and the longest aftermath 8.7 s.
- On the development workstation, one fight at a time, a tick while the winner
  plots took a median of 0.19 ms and at most 0.64 ms. While its shell flies,
  the duel steps again, and a tick took a median of 0.19–0.29 ms, with a 99th
  percentile of 2.2–4.5 ms and at most 8.7 ms, against a fight's median of
  0.09–0.12 ms, 99th percentile of 1.1–2.1 ms and slowest ticks of 5.6–7.6 ms.
  The slow ticks come every half second, when loose dirt that has not yet
  settled tries again: in twelve fights, 31 of the 34 flight ticks over 1.5 ms
  were such tries. The tick the shell bursts on took a median of 1.3 ms, and
  the tick a spaceling sets off on its hop, which looks over its way up to the
  face, a median of 0.40 ms, 0.19 ms over its fight's median tick.

On sw-picade-2, the same eight seeds were fought again with a build that sent
every loser's spaceling out, once with every spaceling waiting for the rescue
beam and once with every one with a winner in view drawing the parting shot.
The fights did not replay exactly: with the parting shot, two left no winner,
against one with the rescue beam. The six spacelings that drew the parting
shot all fled, two on a hop and four at a run. Each fight was traced for 4 s
from the blast and for 4 s from 5.2 s and from 10.5 s after it. From the
blast, loop CPU averaged 11.8 ms either way, with a 99th percentile of 14.2 ms
against 13.8 ms and a slowest loop of 16.6 ms against 16.5 ms. From 5.2 s it
averaged 11.6 ms against 10.1 ms, and from 10.5 s 7.6 ms against 6.0 ms:
shells were still in the air and spacelings fleeing, while those waiting for
the rescue beam had been beamed up. Two loops from 5.2 s, as pods' shells came
down, took 17.3 and 16.8 ms, the extra time spent in the host's tick, and no
display refresh was skipped either way. Traced again with the host's step
timed, from 2.4 s to 6.4 s after the blast, while the winners covered their
spacelings and their shells flew, the step took a median of 1.3 ms against
1.0 ms, with a 99th percentile of 6.4 ms against 1.3 ms and a slowest step of
12.6 ms against 1.6 ms. Each step over 3 ms came after the winner began to
cover its spaceling and before the spaceling fled, many of them half a second
after another, the period at which loose dirt tries again to settle. With
them, 22 of 1,920 loops ran over 16.7 ms, the slowest 21.9 ms, against one of
18.1 ms with the rescue beam, and still no display refresh was skipped. While
fighting, 5 s in, 25 and 27 of 1,920 loops ran over 16.7 ms in the two runs,
the slowest 26.5 and 32.5 ms, and three and four refreshes were skipped. In
the timed run, all seven spacelings that drew the parting shot fled at a run;
one from a pod was knocked over first, and got up.

A local survey of the rebuild fought 60 seeds at each of the same five shapes,
once with every loser's spaceling thrown clear and once with every one in a
pod, each spaceling with a winner in view drawing the rebuild, and 300 seeds
at each shape with the rolls as they fall:

- Of 272 thrown spacelings that drew it, 133 saw their tanks rebuilt and
  climbed in, and the winner's shell scattered the dirt of 111. Eleven, all in
  portrait, lost some of their dirt out of view, and 17 found no way to it or
  no place for the tank. Of 272 from pods, 131 climbed in, 115 saw their dirt
  scattered, 10 in portrait lost some of it and 16 found no way.
- The winner saw 114 of the thrown spacelings and 116 from pods set off back
  to their dirt, and fired at all but four of them, all in portrait, whose
  tanks were rebuilt. Every shell it fired burst within reach of the tank's
  place before the last cell was home.
- The dirt set off a median of 3.7–4.4 s after the blast when the spaceling
  was thrown and 4.2–4.8 s from a pod, and at most 8.3 s. The spaceling was in
  its tank a median of 8.6–9.2 s and 9.0–9.7 s after the blast, and at most
  13.1 s.
- Of the 264 sudden deaths, the winner won 192, the rebuilt tank 44, and 28
  left no survivors. Two ran the full 20 s, both at 5:3, and the rebuilt tank
  won each on armor. The rest lasted a median of 5.0 s and at most 15.0 s.
  The rebuilt tank fired in every one, and the winner in 233.
- A tank fires every 5 s, and the wait stands still while fire is held, so the
  winner's first shot of a sudden death comes 5 s of fighting after the shot
  that destroyed the loser, and lands about 5 s after the fight reopens. It is
  aimed at a tank standing about where the loser stood, by a CPU that keeps
  what it learned in the fight, while the rebuilt tank's CPU starts afresh. In
  133 sudden deaths, the rebuilt tank was destroyed 4.8–5.5 s in, by the only
  shot the winner fired. The rebuilt tank won most often against a winner with
  little armor left: the 44 it beat had a median of 10% left when the fight
  reopened, against 68% for all.
- In each of the 236 sudden deaths that left a winner, the loser blew up into
  the same 24 cells the rebuilt tank was built from, whichever tank it was,
  but for two in portrait, whose pieces took 4 and 8 of them out of view.
- With the rolls as they fall, spacelings got out in 236 of the 1,500 fights,
  and in the 37 without a winner in view, they all took the rescue beam. Of
  the 199 with one, 55 drew the rescue beam, 28 a stowaway, 41 a surrender, 22
  a parting shot and 53 the rebuild. The five shapes fought the same 300 seeds,
  which roll alike at each, so those counts follow about 40 seeds' rolls. Of
  the 53 rebuilds, 27 tanks were rebuilt, 21 had their dirt scattered, four
  spacelings found no way and one lost dirt out of view. Of the 22 winners
  that fired at the dirt, one missed, its shell bursting 34 units from the
  tank's place at 5:3, and that tank was rebuilt. The winner won 24 of the 27
  sudden deaths, the rebuilt tank two, and one left no survivors.
- Every fight came back to idle with nothing left behind. The longest visit
  took 105.2 s, within the 131 s bound.
- On the development workstation, one fight at a time, 24 seeds at each shape
  with every spaceling thrown clear and drawing the rebuild, a tick while the
  dirt crawled took a median of 0.12 ms and at most 0.46 ms when the winner
  did not fire. With its shell in flight, the duel steps again, and a crawl's
  tick took a median of 0.19 ms, with a 99th percentile of 0.5–6.7 ms and at
  most 7.6 ms. A sudden death's tick took a median of 0.16 ms, with a 99th
  percentile of 0.3–6.3 ms and at most 9.2 ms, against a fight's median of
  0.10 ms, 99th percentile of 0.6–5.7 ms and slowest tick of 7.4 ms. The tick
  the tank is rebuilt on took a median of 0.11 ms and at most 0.30 ms, and the
  tick the spaceling sets out on, which finds the tank's place, where to stand
  and its way there, a median of 0.20 ms and at most 0.65 ms.

On sw-picade-2, the same eight seeds were fought again with a build that sent
every loser's spaceling out and gave each with a winner in view the rebuild,
with the winner never seeing it go back, so that every rebuild would finish.
Two fights left no winner, and their four spacelings took the rescue beam. In
the other six, the dirt set off home 3.0–5.0 s after the blast, every tank was
rebuilt and its spaceling climbed in, and the rebuilt tank lost each sudden
death, about 5 s in. Each fight was traced for 4 s from 5 s into the fighting,
from when the dirt set off and from the start of the sudden death. While the
dirt crawled home, loop CPU averaged 11.4 ms, with a 99th percentile of 13.5
ms and a slowest loop of 16.3 ms, and no display refresh was skipped. In the
sudden deaths, it averaged 11.4 ms, with a 99th percentile of 16.6 ms; 13 of
1,440 loops ran over 16.7 ms, the slowest 29.7 ms, and two refreshes were
skipped, never two in a row. In the first fighting, it averaged 11.3 ms, with
a 99th percentile of 16.8 ms; 21 of 1,920 loops ran over 16.7 ms, the slowest
36.7 ms, and five refreshes were skipped, never two in a row. Idle, it
averaged 5.6 ms. A shot at the dirt steps the duel as a parting shot does,
which the trial above measured.

The run data stays local.

Once the last shell resolves, the result is latched. Rapier continues to move
the wreck and the dirt, while duel AI, damage and terrain topology stop
changing until a winner takes a parting shot or a shot at a tank's dirt
crawling home. The duel steps again only while that shell flies, and its CPUs
neither aim, drive nor fire; the shell digs its crater and throws the dirt as
any does, from where its burst cannot reach the winner. A rebuilt tank's
sudden death unlatches the result, and the duel steps as it does in the
fight. Pausing freezes all phases. Reading updates continue throughout. Both
render adapters draw the battlefield behind the face, and shells and their
bursts in front of it. Entry/departure hulls and rescue beams stay strictly
below the standing clock face. Layout changes cancel through the normal owned
cleanup path.

How often the face stops shells depends on the screen. A local survey, with
the rigid hulls Clock's tanks had then, ran 60 fights at each of 4:3, 5:3,
16:9, portrait (0.6) and 4:1, at readings that vary with the seed, and 60
more at 5:3 in 12-hour time:

- At the HyperPixel's 5:3, the tanks land about 105 units apart, in the gaps
  beside the outer digits, and close to about 87 before fire opens, at a
  median of 4.6 s and at most 6.3 s. Learning + move's shells burst on the
  face on 143 of its 156 shots, in 37 of its 40 fights; in 12-hour time, on
  131 of 157, in 34 fights. At 18–32 units the tanks fought 22 apart and no
  shell reached the face.
- At 16:9, fire opens at a median of 7.6 s and at most 10.1 s, and 132 of
  Learning + move's 159 shots burst on the face, in 36 of its 40 fights.
- At the Picade's 4:3, most tanks land in range and fire opens at once. 126
  of Learning + move's 162 shots burst on the face, in 33 of its 40 fights,
  against 89 of 171 at 18–32 units.
- In portrait and at 4:1, no shell reached the face.
- None of Plotting + move's 1,378 shots burst on the face, and all but one
  hit. It won 180 of its 200 fights against Learning + move and lost 9; 10
  left no survivors, and one was a draw.
- The first kill comes at a median of 23 s at 5:3 and 25 s at 16:9, against
  17 s at 18–32 units, and at 18 s at 4:3, against 19 s.
- Two plotting tanks split their fights at 5:3 (10 to 9) and 16:9 (9 to 9).
  At 4:3 the left won 12 of the 13 that had a winner: its hits there do about
  33 damage, and the right tank's about 25.
- The draw, at 4:3, was at full health. The right tank came to rest where
  Scorched's support probes found no track support, and a CPU without
  support neither drives nor fires. In portrait, one tank in 60 was knocked
  off the edge of the hills, as one was at 18–32 units.
- On the development workstation (`--profile ci`), the 99th-percentile Clock
  tick during a fight, as a median over each shape's fights, was 0.9–1.2 ms
  at 4:3, 5:3 and 16:9, 1.4 ms in portrait and 1.8 ms at 4:1. The slowest
  tick was 8.2 ms, at 4:1.

The same survey ran again when loose cells were still scenery, before
[#712](https://github.com/aortez/space-wars/issues/712).

- Between 33% and 45% of the shells that burst on the face knocked nothing
  loose: they burst where a segment had already lost half its cells. The rest
  knocked one cell or two loose, and once three. A fight with face hits lost
  a median of 2.5 to 4 cells, depending on the screen, and at most 6. No more
  than 6 lay loose at once.
- Four in five loose cells came to rest before going home. They came to
  rest a median of 5.0–5.3 s after the burst, most of it the fall from the
  face, and a median of 2.3–2.4 grid units to either side of their place;
  none rested farther than 6.5. None fell out of view.
- Every cell was home 1.5 s after the result was latched.
- At 4:3 and 5:3, every fight that knocked cells loose ended as it did with
  the face kept whole. Slightly fewer shells burst on the face: 126 against
  128 at 4:3, and 145 against 149 at 5:3.
- Run alone, with and without cells coming loose, fights that knocked cells
  loose took about 20 µs more on a median tick, and the same at the 99th
  percentile, within noise: 1.18 ms both ways at 4:3, and 0.94 ms against
  0.90 ms at 5:3.

The survey, run again over 120 seeds at each shape, once with each seed's
dodgers and once with none, found that with rigid hulls most dodges fell short
except in portrait. Dodging tanks drove a median of 1.3 units at 4:3, 1.5 at
5:3 and 2.4 at 16:9, a third of the dodges they drove stopped at a step the
drive check finds too high, and a Plotting shell that a tank dodged still did
a median of 24–26 damage, against 26.5–33 for Plotting's hits on tanks that
don't dodge. With sprung wheels, the same survey found:

- Dodging tanks drove a median of 3.1 units at 4:3 and 5:3, 3.6 at 16:9, 3.9
  at 4:1 and 4.1 in portrait. At 4:3, 5:3 and 16:9, of the 850 shells that
  dodging tanks waited for, they let 22 fly and found no room or no support
  for 149, 18% against 29% with rigid hulls. Of the 679 dodges they drove,
  480 were still under way when the shell landed, 78 stopped at a step and 79
  at a drop; with rigid hulls, 157 of 480 stopped at a step and 61 at a drop.
- A Plotting shell that a tank dodged did a median of 4.2–5.1 damage at every
  shape, against 28.6–32.7 for Plotting's hits on tanks that don't dodge.
- The first dodge driven in each fight fares worse. At 4:3, 5:3 and 16:9, 89
  of those 198 dodges stopped at a step or a drop, against 67 of the 473 that
  came later, and their shells did a median of 24–28 damage, against 4.1–4.5.
- Fights with dodgers ran longer. The first kill came at a median of 18.2 s
  at 4:3, 23.3 s at 5:3, 25.7 s at 16:9, 21.4 s in portrait and 21.5 s at
  4:1, against 18.2, 22.3, 23.9, 19.1 and 17.8 s with no dodgers. Twenty
  fights with dodgers ran the full minute, 3 at 4:3, 7 at 5:3 and 10 at 16:9,
  against five with rigid hulls and none with no dodgers. In each, a dodging
  Learning tank held out against Plotting; in two, it ended ahead on health
  and won.
- In plotting mirrors at 4:3, 5:3 and 16:9, a lone dodger won 36 of the 51
  fights that had a winner, against 28 of 44 with rigid hulls. Plotting won
  234 of the 238 fights there against Learning that had a winner; Learning
  won 3 of the 60 in which it alone dodged, against none with rigid hulls. In
  portrait and at 4:1, Learning won 3 of 34 when it alone dodged, against 2
  of 36 with no dodgers.
- A shell that bursts on the ground instead of a tank throws more dirt loose.
  At the busiest moment of a fight, a median of 26–60 grains lay loose,
  depending on the screen, against 20–50 with no dodgers. Twelve fights with
  dodgers reached 140 grains or more, some of them the 144 that battle debris
  may use, against none with no dodgers.
- With no dodgers, sprung wheels change little else. The face stopped 262
  shells at 4:3, 283 at 5:3 and 249 at 16:9, against 256, 276 and 248 with
  rigid hulls. The tanks reach their range sooner: fire opened at a median of
  4.3 s at 5:3 and at most 4.9 s, against 4.6 and 6.3 s, and at 6.2 and
  8.2 s at 16:9, against 7.7 and 10.6 s. The first kill came 0.1–1.3 s
  sooner. The draw at full health at 4:3 now ends in a kill, and so do the
  two fights at 4:3 whose rigid tanks never settled. One fight in portrait
  now fails to settle instead: its right tank lands on a slope that steepens
  past 35° and keeps moving down it, braked, for the whole 2 s, so the hills
  withdraw.
- On the development workstation, two fights at a time, rigid and sprung
  surveys ran back to back, twice each. Sprung wheels cost nothing per tick:
  the median tick was 84–94 µs, against 94–105 µs with rigid hulls. The
  99th-percentile tick, as a median over each shape's fights, was 0.9–1.2 ms
  at 4:3, 5:3 and 16:9, against 1.0–1.2 ms; 1.3–1.5 ms in portrait, against
  1.4–1.6 ms; and 1.7–2.0 ms at 4:1, against 1.8–1.9 ms. With dodgers, 18–20
  of the 600 fights had a 99th-percentile tick over 4 ms, against 13 with
  rigid hulls, and the slowest tick was 8.2 ms, against 8.4 ms.
- On sw-picade-2, a Pi 4 Picade at 1024×768 with the raster renderer at scale
  1, each build fought the same 12 seeds, half of them with a left dodger,
  traced back to back from start to finish. Fighting, loop CPU averaged
  11.0 ms both ways, with a 99th percentile of 16.1 ms against 16.2 ms with
  rigid hulls, and 12 of 15,137 display refreshes were skipped, against 22 of
  14,933, never two in a row. Idle, loop CPU averaged 5.8 ms against 5.7 ms.

The run data stays local.

| | Learning + move bursts a shell on the face | Plotting + move shoots under it |
| --- | --- | --- |
| 1024×768 | ![A learning tank's shell bursting on the bottom of the 2](screenshots/clock/tanks-1024x768-face-burst.png) | ![Two plotting tanks' first shots passing under the face](screenshots/clock/tanks-1024x768-plotted-pass.png) |
| 800×480 | ![A learning tank's shell bursting on the bottom of the 2](screenshots/clock/tanks-800x480-face-burst.png) | ![Two plotting tanks' first shots passing under the face](screenshots/clock/tanks-800x480-plotted-pass.png) |

Each picture keeps the shells of the frames before it as a trail. On the left,
the learning tank's 50° shell bursts on the bottom of the 2; on the right, two
plotting tanks' first shots pass under the face.

| | Cells knocked loose | At rest on the hills | Flying home |
| --- | --- | --- | --- |
| 1024×768 | ![Two cells flying off the bottom of the 2, half a second after the burst](screenshots/clock/tanks-1024x768-cells-loose.png) | ![Two cells resting on the hills below the 2, whose bottom row shows two dim cells](screenshots/clock/tanks-1024x768-cells-landed.png) | ![Cells from three digits flying home as the fight ends](screenshots/clock/tanks-1024x768-cells-fly-home.png) |
| 800×480 | ![Two cells flying off the bottom of the 2, half a second after the burst](screenshots/clock/tanks-800x480-cells-loose.png) | ![Two cells resting on the hills below the 2, whose bottom row shows two dim cells](screenshots/clock/tanks-800x480-cells-landed.png) | ![Cells from two digits flying home as the fight ends](screenshots/clock/tanks-800x480-cells-fly-home.png) |

The first shell to burst on the face knocks two cells off the bottom of the 2,
which come to rest on the hills; the face draws their places dim. As the
fight ends, every cell still loose flies home from where it lies.
`SPACEWARS_TANKS_ARTIFACTS=<dir> cargo test --locked --profile ci -p
engine-client tanks_shells_burst_on_the_face` regenerates all ten.

| | The dodged shell bursts | Setting off, then the burst, four times larger |
| --- | --- | --- |
| 1024×768 | ![The left tank moved right, with the shell it dodged bursting where it stood](screenshots/clock/tanks-1024x768-dodged.png) | ![The left tank, then 2.6 units to the right, with the burst where it stood](screenshots/clock/tanks-1024x768-dodge-zoom.png) |
| 800×480 | ![The right tank moved left, with the shell it dodged bursting where it stood](screenshots/clock/tanks-800x480-dodged.png) | ![The right tank, then 3.8 units to the left, with the burst where it stood](screenshots/clock/tanks-800x480-dodge-zoom.png) |

At 4:3, a 28-damage hit sends the left tank, Plotting + dodge, 2.6 units
toward the shooter, and the next shell bursts where it stood, for 6 damage.
At 5:3, the right tank, also Plotting + dodge, drives 3.8 units toward the
shooter after a 28-damage hit, and the next shell does 5. Each picture
keeps every shell fired since the hit as a trail.
`SPACEWARS_TANKS_ARTIFACTS=<dir> cargo test --locked --profile ci -p
engine-client tanks_dodge_the_next_shell` regenerates all four.

| | A quarter of a second after the blast | The blast, the pieces flying, landing and turned to dirt, three times larger |
| --- | --- | --- |
| 1024×768 | ![The left tank's turret thrown straight up from the fireball](screenshots/clock/tanks-1024x768-blow-up.png) | ![The left tank blowing apart, its turret highest, its pieces burning on the hills, then dirt under a plume of smoke](screenshots/clock/tanks-1024x768-blow-up-zoom.png) |
| 800×480 | ![The left tank's turret thrown up at a slant from the fireball](screenshots/clock/tanks-800x480-blow-up.png) | ![The left tank blowing apart, its turret falling, its pieces burning on the hills, then dirt under a plume of smoke](screenshots/clock/tanks-800x480-blow-up-zoom.png) |

At 4:3, the left tank comes apart in six pieces, its turret, both wheels and
three pieces of hull, and the blast throws its turret straight up. At 5:3, it
comes apart in five, with two pieces of hull. Each strip shows the blast at
0.05 s, the pieces flying at 0.25 s and landing, still burning, at 0.67 s,
then the dirt they became at 3.1 s, as the winner beams up.
`SPACEWARS_TANKS_ARTIFACTS=<dir> cargo test --locked --profile ci -p
engine-client tanks_blow_apart_and_turn_to_dirt` regenerates all four.

| | The rescue, as the winner beams up | Getting out, standing, waving and the rescue beam, five or six times larger |
| --- | --- | --- |
| 1024×768, thrown | ![The left tank in its wide beam, and the right tank's spaceling lifted in a narrow beam](screenshots/clock/tanks-1024x768-thrown-rescue.png) | ![The spaceling in the air after the blast, down where it landed near a cooling piece of the wreck, waving, then lifted in its beam](screenshots/clock/tanks-1024x768-thrown-zoom.png) |
| 1024×768, pod | ![The right tank in its wide beam, and the left tank's spaceling lifted in a narrow beam beside its open pod](screenshots/clock/tanks-1024x768-pod-rescue.png) | ![The pod thrown out of the fireball, landed with its hatch opening, the spaceling climbing out, waving beside it, then lifted in its beam](screenshots/clock/tanks-1024x768-pod-zoom.png) |
| 800×480, thrown | ![The left tank in its wide beam, and the right tank's spaceling lifted in a narrow beam](screenshots/clock/tanks-800x480-thrown-rescue.png) | ![The spaceling thrown up out of the fireball, down where it landed, waving, then lifted in its beam](screenshots/clock/tanks-800x480-thrown-zoom.png) |
| 800×480, pod | ![The right tank in its wide beam, and the left tank's spaceling lifted in a narrow beam beside its open pod](screenshots/clock/tanks-800x480-pod-rescue.png) | ![The pod thrown out of the fireball, landed with its hatch opening, the spaceling climbing out, waving beside it, then lifted in its beam](screenshots/clock/tanks-800x480-pod-zoom.png) |

Seed 1003 throws the loser's spaceling clear, and seed 2610 sends it out in a
pod, at both sizes. A thrown strip shows the spaceling 0.4 s after the blast,
tumbling out of the fireball, then down where it landed, waving, and lifted out
1.25 s into the beam-up. A pod strip shows the pod in flight a quarter of a
second after the blast, landed with its hatch opening, the spaceling climbing
out, waving beside the pod, and lifted out. `SPACEWARS_TANKS_ARTIFACTS=<dir>
cargo test --locked --profile ci -p engine-client
tanks_spacelings_get_out_and_are_beamed_up` regenerates all eight.

| | Riding out on the winner's roof, as it beams up | Running for the winner, climbing over its turret, sitting behind it and riding out, five or six times larger |
| --- | --- | --- |
| 1024×768 | ![The right tank rising in its beam, the left tank's spaceling riding on its roof behind the turret](screenshots/clock/tanks-1024x768-stowaway.png) | ![The spaceling in the air on its run, climbing over the winner's turret, sitting behind it, then riding the hull up in the winner's beam](screenshots/clock/tanks-1024x768-stowaway-zoom.png) |
| 800×480 | ![The right tank rising in its beam, the left tank's spaceling riding on its roof behind the turret](screenshots/clock/tanks-800x480-stowaway.png) | ![The spaceling in the air on its run, climbing over the winner's turret, sitting behind it, then riding the hull up in the winner's beam](screenshots/clock/tanks-800x480-stowaway-zoom.png) |

| | Drawn to the winner's side, a second into the take | Taken up beside the winner, as it beams up | The flag going up, the winner's beam coming down, drawn up in it, and taken up, five or six times larger |
| --- | --- | --- | --- |
| 1024×768 | ![The right tank's spaceling, its white flag up, lifted in a narrow beam in the left tank's color, the left tank's turret turned toward it](screenshots/clock/tanks-1024x768-surrender-taken.png) | ![The left tank rising in its beam, widened to take the right tank's spaceling up beside it, its flag still up](screenshots/clock/tanks-1024x768-surrender-beam.png) | ![The spaceling raising its white flag, the winner's beam coming down on it, drawn up in that beam, then rising beside the winner in its widened beam](screenshots/clock/tanks-1024x768-surrender-zoom.png) |
| 800×480 | ![The right tank's spaceling, its white flag up, lifted in a narrow beam in the left tank's color, the left tank's turret turned toward it](screenshots/clock/tanks-800x480-surrender-taken.png) | ![The left tank rising in its beam, widened to take the right tank's spaceling up beside it, its flag still up](screenshots/clock/tanks-800x480-surrender-beam.png) | ![The spaceling raising its white flag, the winner's beam coming down on it, drawn up in that beam, then rising beside the winner in its widened beam](screenshots/clock/tanks-800x480-surrender-zoom.png) |

Seed 455 throws the loser's spaceling clear to stow away, and seed 1774 to
surrender, at both sizes. The stowaway strip shows it 0.75 s into its run,
a quarter of a second into its climb, a quarter of a second after it sat
down behind the turret, and 0.83 s into the beam-up. The surrender strip
shows its flag going up a quarter of a second after it turned to the
winner, the winner's beam two-thirds of the way down to it, the spaceling a
second into the take, and the two 0.67 s into the beam-up. Each frame of
these strips is centered on the spaceling.
`SPACEWARS_TANKS_ARTIFACTS=<dir> cargo test --locked --profile ci -p
engine-client tanks_spacelings_stow_away_or_surrender` regenerates all ten.

| | The parting shell's flight, as it bursts | The escape | Covered, running clear, the shell coming down, its burst and the escape, five or six times larger |
| --- | --- | --- | --- |
| 1024×768 | ![The right tank's shell arcing over the valley and bursting where the left tank's spaceling stood, the spaceling standing clear of it](screenshots/clock/tanks-1024x768-parting-shot.png) | ![The left tank's spaceling running off the left side of the battlefield, the right tank's barrel still raised along its arc](screenshots/clock/tanks-1024x768-parting-escape.png) | ![The spaceling facing the winner as it fires, running clear, standing clear as the shell comes down and bursts where it stood, then running away over the hills](screenshots/clock/tanks-1024x768-parting-zoom.png) |
| 800×480 | ![The right tank's shell arcing over the valley and bursting where the left tank's spaceling stood, the spaceling standing clear of it](screenshots/clock/tanks-800x480-parting-shot.png) | ![The left tank's spaceling rising past the face on its jetpack, trailing smoke](screenshots/clock/tanks-800x480-parting-escape.png) | ![The spaceling facing the winner as it fires, running clear, standing clear as the shell comes down and bursts where it stood, then rising on its jetpack](screenshots/clock/tanks-800x480-parting-zoom.png) |

These pictures show seed 18182 before fallen cells joined the fight. Use
seed 12454 to see both escapes now. The loser's spaceling is thrown clear
and the winner takes a parting shot at it. Each first picture keeps the
shell's whole flight as a trail. At 4:3 the spaceling runs off the side.
At 5:3 the side lies farther off and it rises out of view on its jetpack.
The escape shows it a fifth of a second before it leaves the view. Each
strip shows the spaceling as the winner fires, a quarter of a second into
its dodge, the shell a fifteenth of a second before it lands and the burst
as long after, then the spaceling half a second into its escape. The two
frames around the burst are centered halfway between the spaceling's old
and new positions. The other frames follow the spaceling.
`SPACEWARS_TANKS_ARTIFACTS=<dir> cargo test --locked --profile ci -p
engine-client tanks_the_winner_takes_a_parting_shot` regenerates all six.

| | The dirt halfway home | The rebuilt tank's shell, as it bursts | By its dirt, the dirt crawling home, the last cells coming in and climbing in, five or six times larger |
| --- | --- | --- | --- |
| 1024×768 | ![The left tank's spaceling standing by its tank's dirt, the cells rising from the hills, the right tank waiting](screenshots/clock/tanks-1024x768-rebuild-crawl.png) | ![The rebuilt left tank's shell arcing over the valley and bursting on the right tank](screenshots/clock/tanks-1024x768-rebuild-shot.png) | ![The spaceling by the dirt, the cells rising toward the tank's place, the tank's shape nearly whole, then the tank in puffs of dust with the spaceling climbing onto it](screenshots/clock/tanks-1024x768-rebuild-zoom.png) |
| 800×480 | ![The left tank's spaceling standing by its tank's dirt, the cells rising from the hills, the right tank waiting](screenshots/clock/tanks-800x480-rebuild-crawl.png) | ![The rebuilt left tank's shell arcing over the valley and bursting on the right tank](screenshots/clock/tanks-800x480-rebuild-shot.png) | ![The spaceling by the dirt, the cells rising toward the tank's place, the tank's shape nearly whole, then the tank in puffs of dust with the spaceling climbing onto it](screenshots/clock/tanks-800x480-rebuild-zoom.png) |

Seed 18495 throws the left tank's spaceling clear, the left tank loses at both
sizes, and its spaceling rebuilds it; the winner does not see it go back.
Each strip shows the spaceling by its dirt a tenth of a second after the
dirt sets off, the dirt 2 s into its crawl home, the last cells coming in at
3.75 s, and the tank whole, in puffs of dust, a third of a second into the
spaceling's climb. Once rebuilt, the
left tank fires first in the sudden death, and that shell destroys the winner;
the second picture keeps its whole flight as a trail.
`SPACEWARS_TANKS_ARTIFACTS=<dir> cargo test --locked --profile ci -p
engine-client tanks_a_spaceling_rebuilds_its_tank` regenerates all six.

`clock state` includes phase, support, world positions, hull and terrain IDs,
health, the two CPUs (`cpu`), whether each is dodging a shell (`dodging`),
shell/shot counts, the shells the face stopped (`face_hits`), the cells they
knocked loose (`knocked_loose`), the losers' pieces not yet turned to dirt
(`pieces`), how each side's spaceling gets out if its tank blows up
(`ejections`), each spaceling that has got out with the ending it drew, the
one it is on and why it fell back, its phase, position and knockdowns
(`survivors`), the shells each tank has fired (`tank_shots`), a tank being
rebuilt, how far it has got, the fight's first result, whether the winner
fired at the dirt and how long the sudden death has lasted (`rebuild`),
conversion accounting and any settling failure in `tanks`. A spaceling a
fight leaves stranded keeps the ending and the phase `stranded` there until
the fight is over, and from the moment the hills begin to withdraw it is
reported beside `tanks`, in `stranded`.
Values with a `_milli` suffix use thousandths of their inspection
unit (positions, area and mass use host units). The tanks' armor takes shells
and contacts through the shared material model, as Scorched's does. Damage to
resident plants remains follow-up work (#297): the exposed impact notifications
don't yet reach plant tissue. Contact-driven
bank fracture is disabled in Clock's arena; blast destruction and weak-bank
collapse remain active.

The local render test `tanks_render_both_adapters_and_controls_without_covering_the_reading`
exports captures when `SPACEWARS_TANKS_ARTIFACTS` names a directory outside the
repository. It exercises the production raster adapter and the production vector
paths rasterized through Slint's SVG loader; it is not a live GPU/device test.

### Stranded spaceling

A spaceling that a [Tanks](#tanks) fight's hills leave behind stays on the
clock for a while as a tiny visitor, one at a time. It comes no other way. It
is the fight's spaceling still: the physics crate's body at the fight's size,
a quarter of a lit block tall, in its team's color, and it falls at the
room's pull, as the fight's bodies did.

**Where it stands.** It stands on lit digit blocks and walks the floor. A
block holds it when its cell rests whole at a place in the face, as the
[digit surfaces](#following-the-digits-surfaces) say, with no lit cell
directly over it. A cell counts where it is, which after a Cell Swap is not
where it was lit. A digit with a cell that an event is moving, fading or has
knocked loose has no such block until all of it is at rest again. In dry
weather the spaceling prefers the top of a column. A lower ledge can
give it a foothold when the top is beyond a single charge. It brings
one perch to the arena, a solid square under the block it stands on.
The perch stays there while it charges, then moves to the destination
once the pilot pushes off. A piece of loose wood touching that perch
can keep the square solid after takeoff. The grove supplies the square
until the pilot comes back, the wood leaves or the cell goes. During
a spider visit the wood can rest on the spider's solid cells. Aquarium
also supplies a solid face when it shares the arena with a duck. The
birds bring perches of their own. The pilot can rest on the closed
floor, on either bank of an open drain and on Meltdown's moving bed.

**Getting about.** Both the visitor and the escaping survivor use the
same physical jetpack as Spaceling Lab and Spacewars. When the hills
withdraw, the visitor starts with the velocity and energy it had in the
fight. It steers with ordinary movement and jump inputs. The pack can
accelerate upward at 40 m/s², climb at 9 m/s and steer at 10 m/s across,
relative to its takeoff surface. Its flame and smoke follow actual thrust.

Takeoff costs 12% of a full charge. Holding an unboosted jump to its
peak costs about another 8%. A full reserve buys 3.4 seconds of thrust.
With Jump released, a balanced pilot on the ground recovers 25% of
the reserve per second at rest and [15% per second at full walking
speed](design/spacelings.md#walking-jumping-and-jetpack-charge).
The pilot budgets for launch, flight and braking. It can wait
out a blocked route or recharge on a ledge before a long trip. In a
tall room even the lowest ledge can be out of reach. The pilot keeps
exploring the floor there.

The pilot climbs beside a digit until its boots clear the edge, coasts
under gravity and brakes for the first solid surface on the way down.
A diversion back up costs extra energy to arrest the descent. A normal
landing requires support, balance, a relative speed of at most 0.65 m/s
and a position within 18 cm of the goal. The pilot can still be knocked
down or killed in flight.

The pilot stands on a block for 6–14 s before choosing among eight
nearby tops. Four times in ten it tries the floor within 25 m across if
there is a dry spot. It takes one to three walks of 6–24 m at 45% of
walking speed, resting 1.5–4 s between them. A private random stream
seeded by the fight makes the stay replayable.

**Its flag.** Landing on top of a digit while no flag stands on the clock
and no rain falls, it plants one over 0.8 s: a stick with a cloth in its
team's color. The flag stands until its block goes, when that digit changes
or an event moves it or takes it apart, whether or not the spaceling is
still here.

**Rain.** The spaceling shelters on a lit block under another in the same
column. It favors the smallest gap overhead. Among those roofs it will
spend up to 6% of a full charge beyond the flight to the nearest ledge
to reach a better shelter. On a face with no cover, such as the dashes
of an unknown time, it waits on top of a block.

If rain catches the pilot descending to the floor, it diverts to cover
if it can. It can also finish the landing on a dry panel and
recharge. It checks that the panel is still there, that it can land
with the charge left and that a full pack would put a roof in reach.
If that gets it back to a proven step, it can stay on approach even
when a closer roof is in range.

The pilot [remembers what kept it dry](design/spaceling-scavenging.md#which-shelter-is-worth-another-visit)
throughout its stay. A second of standing dry during rain earns trust.
Half a second of continuous runoff at boot height outweighs a dry start.
A shower counts at most once against each footing. A good visit in a later
storm can earn that trust back. The pilot keeps separate records for the
bare ledge and the piece of wood on it.

Some roofs drip. If water reaches 5 cm up its boots for half a second
straight, it looks for a drier ledge on the same digit. A puddle can drain
in the time it takes to cross to another digit. To try a bare ledge on
a neighboring digit the pilot waits for waist-deep water, at least a
second of wet boots and at least the time needed to cross at full speed.

It will fly level or up, to a gap no taller than its own, clear of crows
and the floor pools. It remembers where it has seen a centimeter of water
on the ledge or its roof, or a drop in the gap, and rules those places out
for the shower. It tries its own digit first, then either neighbor.
Within each group, the same allowance for a better roof applies.

If none of those roofs qualify, a wooden step may still rise above
the runoff. From bare stone or a braced step the pilot checks for a
reachable dry top on another cell at least as high, under a roof at
least as low. It tries its own digit first. After a full second of
wet boots it can cross to a step on the next digit. From stone it
needs a step that kept it dry before. From a braced step it needs a
better one. The pilot avoids leaving a loose step for another piece
of wood in a flood.

It keeps the peak water depth on each half of each covered ledge for
the next wood trip. A new shower replaces these readings. When a digit
changes, the pilot forgets the readings and the old footholds for that
slot. Puddles on a digit are visible from 1 cm deep.

It makes at most one such move per shower, even if its new ledge floods.
A crow, a lost perch or rising floor water can still send it elsewhere.
Runoff on a digit doesn't lift the suit or cost it air. Once the rain
clears it stands another 2–4 s.

**Swimming.** When a basin reaches its waist, the spaceling gives up its
perch and starts swimming. Water over the visor also interrupts a jetpack
flight. The suit enters the pool with its current velocity and charge.
The same capsule it walks in gets lift and drag from the pool, as
a duck does. Fully submerged, the suit displaces its own weight. Kicking
lifts the pilot, and as the visor comes clear it eases off and treads water.
It paddles toward the nearest of the highest ledges clear of the crows.
Half a second with the visor clear lets it light the jetpack again. It
flies to a dry top when one comes within reach.

The suit holds 24 seconds of air. The pilot uses it while the visor is
underwater and recovers four seconds per second above water. If it runs out,
the rescue beam takes it home. Rain, melting snow, Meltdown and Aquarium all
use the same test against the floor and course pools. Rain also stores
runoff on individual digit cells until enough collects to drip. This water
can prompt a change of shelter without lifting the suit or costing it air.
Swimming does not change the water level.

**The crow.** It keeps 3 pitches clear of a crow and of where the crow is
going: when either comes within that of where it stands or is going, it
flies to a place clear of both, if there is one, and looks again a second
later. The birds at the [chess board](#chess-board-405) wait for it to
leave, so it never meets their crow. The magpie comes only with Coins, which
the spaceling does not stay for.

**Knocks.** A pilot knocked down waits to settle and presses jump to
stand. It can try again if something blocks it. After six seconds without
recovering, it calls for the beam. Once back on its feet, it can fly back
to a lost perch. The visitor measures a blow by the unexpected change in
its velocity. A blow at least 2.3 times the knockdown threshold, adjusted
for the room's pace, kills it.

**Falling.** Falling's bars and the spaceling share the arena, with walls
of their own at the sides of the view, and the floor's drain opens under
the middle. As the digits break loose, the pilot climbs for half a
second to clear nearby bars and heads for the outer edge of its bank.
Bars can catch it in flight and can land on the bank before it does.
On foot, it stops walking as the bars begin to come down and
a fifth of a second later it looks
up. It reckons where each lit cell of the bars will come down through its
height within 3.3 s, from how the cell moves and the room's pull, and runs,
at full walking speed for the nearest stretch
of its bank that none will come down on, short of any bar lying on the floor
in its way, past those coming down between before they do. It looks again
every twentieth of a second as it runs, and stands once it is there or once
nothing is coming down where it stands. With no such stretch it can reach in
time, it runs for the nearest one clear of them anyway, and with none at
all, for where they come down last. A bar thrown back off a wall or another
bar can still catch it. Once they have gone, it stands a while and goes on.

**Dead.** Killed, it lies where it fell, its suit dulled, and whatever meets
it pushes it about. Once it has lain still for a second, on the floor or,
once the bars have gone, anywhere, or at most 10 s after the blow, it turns
to dirt over a second, going the color of the earth as it fades. Its remains
become dirt in the floor's soil through the intake Grass uses: the 2-unit
column under where it lies and the one either side, 3 cells deep, wherever
the floor holds soil, so none over the open drain. Remains a blow has thrown
against a wall, under a side of the frame, turn to dirt as near them as the
floor shows, with all three columns in view. While Grass's switch is
on and no grass grows yet, and the middle column took dirt, a grass seed
takes root in it, the clock's grass while it lives, as the Grass event's
seeds are. Remains that
fall down the drain or out of view leave no dirt. An event it would not stay
for alive starts it turning to dirt at once. Either way its stay ends as
`died`.

**Nowhere to stand.** With no usable floor or ledge, the pilot aims
3 m above its feet. It pulses the pack to hover and watches for a landing.
A full reserve buys only a few seconds. With no landing in sight it
calls for the beam at 6% energy. It also calls for help if an obstructed
trip takes 12 seconds and it has no footing. A branch can keep the
pilot off the exact mark even when it has landed safely. In that case
it can rest where it stands.

| While | The spaceling |
| --- | --- |
| Color Cycle, a crow, Grass or a spider | Carries on. |
| Rain | Shelters. |
| Evergreen or Snow | Prefers a digit. When even a full charge cannot reach one, it can land on a vacant floor panel, ride it down as the snow melts and recharge. It waits for the ordinary floor before moving wood. |
| A duck, automatic or a player's | Leaves the floor for the digits until the course has gone. |
| Digit Slide | Leaves a digit that slides, at once, for another block. The other digits hold it as before, and the one that slid does again once it rests. |
| Cell Swap or Slot Machine | Has no block to stand on while cells are on their way or the reels turn, so it goes down to the floor until they rest, or hovers where it is if the floor is not there either. |
| Falling | Takes off from its digit as its block drops away, or runs from the bars on the floor, which may knock it down or kill it. With no room for the bars in the arena, they fall in a world of their own and it leaves in its beam as the event begins. |
| Meltdown | Can rest on a moving panel, swim as the water rises and return to dry ground. |
| Aquarium | Swims as the water rises, then takes off for a dry ledge as it drains. |
| Explosion, Coins or Marquee | Leaves in its beam as the event begins. |
| The next Tanks fight | Leaves in its beam as the hills rise. |

**Leaving.** It leaves in a beam, as a spaceling the rescue beam finds does:
a narrow beam in its team's color comes down on it over half a second, then
lifts it 10 units over 1.5 s as it fades. The beam comes when an event it
does not stay for begins (`event`), when it runs low in a hover or cannot
reach a safe landing or get up (`no-place`), when its air runs out
(`out-of-air`), and at the first change of the
time once it has stayed 20 minutes (`time-up`), or 90 s after that if the
time has not changed, as an unknown time does not. A resize ends its stay at
once and takes the flag, and a restart begins with neither.

**Fallen wood.** Between events, a visitor can make a trip to a loose
evergreen segment resting on the closed floor. On a long crossing, it
can land partway across the room to recharge. If the pickup is on the
far side of the log, the pilot checks for room to fly over the pile
before leaving the stop. When wood blocks the usual flight, the pilot
checks a higher crossing if it has the charge and room to descend.

After rain, the visitor prefers to
[build a step](design/spaceling-scavenging.md#a-step-above-the-rain)
on a covered ledge where water rose at least 5 cm on both sides.
If a step would have cleared the shallower side, the pilot checks
the route and the jetpack charge needed. It cuts a quarter off the bare
end, carries it up beside the digit and lands on the ledge. Once the
wood settles, the pilot jumps onto it. If it rolls underfoot and settles
flat within reach, the pilot can try one more short jump. The wood must
support the pilot for half a second on the ledge. The pilot then waits up
to 75 seconds for the next event. The wood displaces runoff and turns
drops aside. A deep flood can still drive the visitor away and wash the
step off the ledge.

For a floor delivery the pilot checks for a reachable bare end, a half
log light enough to lift and room overhead. If all three checks pass,
it spends a second cutting the log in two. The tip keeps the needles
and cones. The pilot grips the bare half, jumps, flies it four meters
and opens its hand after landing. Otherwise it tries to pull the whole
log on foot.

If a pull stalls, the pilot eases off or lets go to cut a tip free.
After a slip on foot it waits for the wood to settle, checks the route
and takes a fresh grip. It can retry once on the same trip. The original
mark and 30-second limit stay put. Either delivery requires the wood to
rest within 35 cm of the mark for half a second on the intended support.
A knockdown, a disappearing ledge or losing the load in flight ends the
attempt. A new event usually ends it too. The pieces stay in the room.
See [the replays](design/spaceling-scavenging.md#when-the-first-pull-fails).

**A second shelter.** Early in the watch the pilot may
[build another step](design/spaceling-base.md#choosing-a-second-refuge)
on a higher ledge of a different digit. It leaves the first step in
place. It cuts another log, carries the piece to a lower ledge and
climbs onto it to recharge. With room to take hold again and a clear
path up, it flies the same piece to the higher ledge. Rain can interrupt
the job. With the wood in hand it may finish a lift to a dry landing.
Without a useful cut the pilot can scout a promising roof on its own.

**Securing the first step.** While the pilot is upstairs, the empty
step can float. If both halves of its ledge flooded deeply enough,
the pilot can [build a brace](design/spaceling-joinery.md). It cuts
a smaller block from the matching remnant on the floor. It can land
beside the step or land on top and tip the block over the edge. The
pilot jumps onto the new block, turns to reach the old step and works
for one second with a free hand. Both pieces must stay level on the
same support with their edges within a centimeter.

Two gold inlays mark the peg into the ledge and the joint between
the pieces. Both carry load and can break. The pilot can return to
the upper step and leave the brace to hold through a flood. A change
of digit releases the peg even if the same square lights up again.
The two pieces can fall together.

**Rebuilding.** When the water drains, the pilot can
[look below the old ledge](design/spaceling-salvage.md) for the joined
pair. If both pieces have settled together on the floor or a low bank,
it can stand on the block and spend a second opening the joint. It
carries the step up first. With the upper refuge still available, it
can come back for the block and brace the step on the new digit.
If rain interrupts the work, the pilot can still leave the loose
pieces and return to its higher step once it has steady footing.

Up to six pieces can turn drops aside on the digits. Each ledge
accounts for the pieces together when displacing runoff. The water
solver reserves a quarter of the width for flow. Excess pieces still
feel buoyancy.

**Using a salvaged motor.** If the pod leaves a usable motor, the pilot
can [test it on a block of wood](design/spaceling-workshop.md).
It looks for a covered ledge and space to lift a plank there. A clear
climb lets it take the plank by hand. If an obstacle blocks the lift
but the plank fits underneath, the pilot can
[send the sled ahead](design/spaceling-freight.md) and fly over to
collect the load. The motor has its own finite charge. One test burn
leaves half a second for transport.

**Coming back.** When rain finds the pilot out in the open, it checks
its [remembered steps](design/spaceling-scavenging.md#back-before-0330)
first. Each needs the same piece on the same covered cell, a stable
top high enough to keep its boots dry and room to land. The pilot
favors a step at its feet, then a direct flight and better protection.
On a tie it favors the loose step over a braced one. The pilot's weight
can hold the loose piece down. Lower charge cost breaks any remaining
tie.

Between two steps that have yet to prove themselves, the pilot compares
the same complete storm at both installed heights. A step wins that
comparison if water reached boot height for at least a second less and
visor height for no longer. Only a visit can earn a dry record. The
stricter peak depth test still applies to moving wood to a new site.

Once the pilot has spent a second with wet boots, it can use readings
from the current shower to decide whether to cross to a step on the
next digit. Both steps need readings over the same span. The same
boot and visor limits apply.

The pilot aims for the wood where it lies now. If the wood rolls
during the approach, it can land on the supporting ledge and try the
step again once it settles. After two showers soak it on the step,
the pilot will try a nearby roof that previously kept it dry if the
roof is at least as low.

The pilot [checks how far it will fall](design/spaceling-base.md#choosing-a-landing-during-a-dive)
before the pack can stop a dive. It passes up a landing too close for
a safe turn. If the wood is out of reach, the pilot can land on a
closer block in the same row and recharge for the last hop. It can
also finish braking over a dry floor panel to recharge. From the
ground it can fly straight to a proven step if there is room to climb
or brake before a bank and enough charge for the flight. Otherwise it
can choose a covered stop and check the step again before leaving. On a
climbing approach to a step, the pilot looks ahead one braking
distance each tick to clear branches without delaying the crossing
for a distant tree.

A change from 03:27 to 03:28 leaves a step on the 2 alone. At 03:30
the 3 replaces every cell of the 2, including the bottom row that
looks unchanged. The old support goes and the wood can fall. If a
spider is visiting, its new cell can catch the wood. The pilot still
loses the old site. Once the spider leaves, that cell goes with it.
A resize also retires the support before the grove moves to fit the
new view.

If a digit changes just as the pilot is landing, the new digit can
[catch the pilot](design/spaceling-salvage.md#two-interrupted-landings)
on a fresh, dry block under both boots. The pilot can also land
beside a step on the way down to the floor. When the flight times
out, it checks for a solid ledge supporting the suit before calling
for a rescue.

**Moving a step.** If the wood is still there but the pilot got wet
on it in two showers, it can [move the same piece](design/spaceling-base.md)
during the next quiet spell. It needs a better site on the same digit,
a clear route and enough charge for the loaded flight. It steps down,
turns to grip the wood, flies it across and jumps back on. Rain before
the grip sends the pilot back onto the old step. With the piece in hand,
it can finish the move while the landing stays dry.

**Repairing a step.** When the most recent delivery has cleared its
ledge, the builder can [look for it below](design/spaceling-scavenging.md#repairing-a-lost-step)
during a quiet spell. It searches one cell to either side of the last
sighting. If it sees the piece resting on the floor, it can cross over
to grip it from the other side. A matching recess on a new digit can
take the step again. The pilot checks the new surface and uses fresh
water readings when available. After it has lost two steps on a ledge
or seen a digit change twice, the pilot prefers a steadier location.
An alternative must be within 6% of a full charge of the cheapest
feasible lift for that piece. Every lift keeps the landing reserve.

If recovery fails, the pilot can cut another loose log for a useful
step. The search and either kind of repair share a 30-second budget.
A later loss can prompt another search. The pilot skips the search
if that step soaked it twice and a proven roof at least as low is in
reach. It can still return to an earlier step or move it after an
abandoned job. If rain interrupts a climb and the pilot stands dry
on the wood, it can return to that spot in another storm. The job
still reads `abandoned`. Floor deliveries stay one-off jobs.

The optional `stranded.spaceling.wood_trip` in `clock state` shows
the latest job and identifies its wood by `entity`. Its `stage` is
`approaching`, `cutting`, `pulling`, `carrying`, `settling`, `climbing`,
`fitting`, `delivered` or `abandoned`. A step trip includes `step_on`,
the zero-based digit slot, column and row of the target ledge. A floor
delivery omits it. When the pilot flies the bare piece, `entity` follows
that piece and `cut_from` names the original log. When it pulls the shortened tip,
`entity` stays with the original log and `offcut` names the bare half
left behind. The three horizontal positions `from_milli`, `goal_milli`
and `at_milli` give the start, target and last observation in millimeters.
The last observation stops updating when the trip ends. While fitting,
`entity` names the smaller block. Landing back on the upper step after
building restores that step's delivery record.

Returning for shelter leaves the delivery record alone. Moving a step
changes the target and keeps both wood IDs. A repair starts a new trip.
During the search, `approaching` shows the missing piece
and its last known position. A fresh sighting updates the pickup point.
If the pilot chooses a replacement log, `entity` follows that log and
then the new offcut.

**In the arena.** Its claim, `stranded`, reserves a body and perch with
one collider each, and one hand joint. The arena keeps that room whether or not a
spaceling is there, in the duel as out of it, so the hills can always leave
one behind, and the arena keeps a floor under it
([arena](#sharing-the-runs-physics-arena)). A fight cut short before its
hills begin to withdraw takes its spaceling with it. Once they have, the
spaceling is the clock's and stays. Its claim keeps the fight's world, and
with it the contact capture the fight turned on, with nothing bound
([Tanks](#tanks)). Falling, begun while it stays and no visit holds the
arena, claims the arena beside it, `event`, for its bars, its letters and
its two walls, and the arena keeps its floor, with the drain open, under
them.

`clock state` reports `stranded` once a fight has left a spaceling behind.
`spaceling`, while one stays, gives the fight it came from (`fight_id`), its
side (`slot`), its phase (`flying`, `hovering`, `standing`, `walking`,
`dodging`, `planting`, `sheltering`, `swimming`, `getting-up`, `beamed-up` or `dead`),
its age, where its feet are, the block it stands on or is going to (`perch`,
as digit slot, column and row, and null away from the digits), its flags, flights,
the charge left (`energy_milli` from 0 to 1000), whether the pack applied
thrust this tick (`jetpack_active`), knockdowns and dodges, the air used
(`breath_used_ticks` at 60 ticks per
second), and why it is `leaving`. `flag`, while one stands,
gives its block and its age. `accounting` counts the spacelings the run's
fights have left behind and what became of them: `time_up`, `event`,
`out_of_air` and `no_place` for those a beam lifted out, `cleared` by a resize,
`lost` out of view, and `died` of a blow. In one visit at 16:9, the minute turned from
12:39 to 12:40 during the climb. The pilot aimed for a new ledge on
the 4. The two flights below count that change of goal in midair.
After the suit recharged, `spacewars-cli clock state` printed

```text
Stranded spaceling: right tank's, from fight 1, standing, age=390 phase tick=90, position=[22109, 1598], facing right=true, perch=Some([2, 3, 4]), flags=1 flights=2 energy=1000/1000 jetpack-active=false knockdowns=0 dodges=0 breath-used-ticks=0
Stranded flag: right tank's, on block [2, 3, 4], age=90
Stranded so far: 1 left behind; beamed out time-up=0 event=0 no-place=0 out-of-air=0; cleared=0 lost=0 died=0
```

The jetpack tests check that the handoff keeps velocity and charge, a
solid ceiling stops the climb, and a recharge needs a real foothold.
They also cover a change of course during a dive, a vanishing digit,
a hover that spends the last usable charge and a long trip to wood.

`cargo test --locked -p scenario-clock stranded` covers the blocks a face
gives it and those a Cell Swap leaves, the hills leaving it behind with its
own claim and body, one at a time, a fight cut short before and after, its
stays on digits and floor, a seeded replay, the time limit and the wait for
the time to change, with the time unknown too, the beam before each event
it does not stay for and its stay through the others, a digit changing
under it, a Digit Slide, sheltering from Rain with and without cover, the
crow, a duck's course, hovering while the reels turn over that course and
the beam that comes when nothing is left to stand on, a knock off its block,
a resize, and the next fight starting with it on the floor. For Falling they
cover its bars coming down in its world as it takes off from its digit, its
run out from under them on the floor, a bar that knocks it down and leaves
it to get up, one that kills it and the dirt and grass its remains turn to,
its remains going limp and coming to rest where the blow leaves them, no
dirt over the open drain, remains under a side of the frame turning to dirt
where the floor shows, its beam when the arena has no room for the bars
beside it, and a stay through Falling replayed from its seed. The physics
crate's spaceling tests that a body left limp with nothing driving it
comes to rest, where one left on its feet glides on. The fight's side is
under `events::tanks`: the even draw among six endings, and the beam for a
spaceling that is not on its feet when the winner goes up.

**Earlier flood trials.** These trials used the scripted flight path
before the move to the physical pack. In 96 visits the fight left one
pilot behind by design. Each of eight seeds (41–48) had its own fixed reading, from 10:00
through 17:49 in steps of 67 minutes. At 4:3, 5:3 and 9:16 the pilot started
each event twice, first from its digit and then from the floor below it.

- In all 48 Meltdowns the pilot hovered above the melt and stayed.
- In Aquarium all 24 digit starts and the 16 landscape floor starts reached
  the surface and returned to dry ground. The median air use at its peak
  was 5.3 seconds, with a range of 1.9 to 15.8 seconds.
- In the eight portrait floor starts the rising water overtook the jetpack.
  The pilot was about 148 m below the surface at the deepest point. All
  eight needed rescue. These trials deliberately gave each starting place
  equal weight, so they do not estimate how often a pilot needs rescue in
  ordinary play.

The following two strips track the pilot in seed 9715. The current replay
starts Aquarium as soon as the hills have gone. The water can reach the
visitor before it finishes planting its flag. The pilot kicks upward and
treads water. As the pool drains, the pack brakes the descent to a dry ledge.
Regenerate the strips with `SPACEWARS_TANKS_ARTIFACTS=<dir> cargo test --locked
--profile ci -p engine-client tanks_a_stranded_spaceling_surfaces`.

| Screen | Aquarium close-ups |
| --- | --- |
| 1024×768 | ![Pilot under water, then at the surface and back on a digit](screenshots/clock/tanks-1024x768-stranded-swim-zoom.png) |
| 800×480 | ![The same swim and landing on the smaller screen](screenshots/clock/tanks-800x480-stranded-swim-zoom.png) |

**A leaking roof.** These timings and trial counts also predate the
physical pack. At 08:08 the visitor shelters on the right of the
zero after the colon. Water collects around its boots. It flies across the
zero and lands under the left stroke, which stays dry. At 1024×768 it
took off on tick 424 of the shower and landed on tick 467. In a replay
of the same 20 seconds, the move cut the time with water at its boots
from 12.15 s to 0.55 s. The water on both ledges was the same in both
runs.

| Screen | Water at the boots, crossing the digit and back under cover |
| --- | --- |
| 1024×768 | ![The visitor lifts out of the runoff and lands on a dry ledge](screenshots/clock/tanks-1024x768-stranded-runoff-zoom.png) |
| 800×480 | ![The same flight on the smaller screen](screenshots/clock/tanks-800x480-stranded-runoff-zoom.png) |

To repeat the visit, use seed 9715 at 1024×768 or 16492 at 800×480, Classic
digits, steady lamps, automatic events off and a fixed reading of 08:08:50.
Preview Tanks, let it end and wait three seconds before previewing Rain.
Regenerate the strips with
`SPACEWARS_TANKS_ARTIFACTS=<dir> cargo test --locked --profile ci -p engine-client
--bin engine-client tanks_a_stranded_spaceling_moves_out_of_the_runoff`.

Each trial replayed the same fight, face and shower with and without
the move. The first 270 visits used four seeds and five readings. Another
360 used five other seeds and six readings. Water reached the boots in
545 of those 630 visits. The pilot moved 54 times on its own digit and
16 times to a neighbor. On those 70 visits, time with water at the boots
averaged 11.20 s before the change and 1.72 s after. In 51 it stayed dry
from landing to the end of the rain, all on Classic. The other three
fonts offered few ledges clear of runoff.

In another 144 visits with Heavy rain, the pilot moved 67 times. After
choosing the rule we tried 12 more seeds and 36 new readings on all four
fonts. Of those 144 fights, 142 left a visitor. Eight of them moved.
All the readings stayed fixed and the seeds favored a stranded visitor,
so the counts describe these trials only.

Across those 916 paired visits, all 145 moves reduced time in pooled
water at both the boots and the top of the suit during the 20 s of rain.
Falling drops touched the suit for longer in 16 visits.

Counting the time it took the ledges to drain, two moves left the boots
wet for longer. Both got the top of the suit clear sooner. At 08:08 on
the portrait Sans face, seed 20362, the pilot traded 0.67 s more water
at the boots for 11.90 s less at the top of the suit. At 19:02 on the
5:3 Classic face, seed 105509, the trade was 4.70 s more for 2.52 s less.

Six more visits ran with the clock advancing, starting the first shower
at 08:08:50. Tanks left the pilot on the 4:3, 5:3, 16:9, 9:16 and 0.6
faces. At 4:1 the fight had no room, so that visit began with a stranded
pilot. Each faced four showers, first Varied, then Light, Medium and Heavy,
four minutes apart. All six stayed through them without spending air and
left on their usual timer.

**Earlier visits.** Before the spaceling could swim, a local survey fought
60 seeds at each of five shapes, 4:3, 5:3, 16:9, portrait (0.6) and 4:1,
once with every loser's spaceling thrown clear and once with every one in
a pod, each drawing no beam, and followed each
spaceling the hills left behind for two minutes with no events and the time
standing still. Longer stays ran with the time moving: 20 seeds at each
shape with only the events it stays through, on the calm profile and again
on the demo profile, and 40 seeds at each shape with every event on the
calm profile. A last survey fought 300 seeds at each shape with the rolls
as they fall:

- 298 of the 300 fights each way left a spaceling stranded. In two portrait
  fights the loser was out of view when it was destroyed, so nothing got
  out. In the 26 fights that left no winner, the other loser's spaceling
  took the rescue beam, as the clock holds one at a time.
- The hills left it behind a median of 6.0 s after the blast when it was
  thrown and 7.3 s from a pod, and at most 8.7 s.
- In its first two minutes none was lost or knocked down, and each planted
  one flag, which still stood at the end. It flew a median of eight or nine
  times, none for longer than 3 s, and spent 63% of the time standing, 24%
  walking and 13% in flight.
- With only the events it stays through, every stay ended in its beam at the
  first change of the time after 20 minutes, 20.0–21.0 minutes after the
  hills left it: 100 on the calm profile and 99 on the demo profile. The
  run of the hundredth, at 4:1, stopped when an automatic duck's buoyancy
  check failed in Rain, which happens with no spaceling on the clock too
  (#723).
- None left for want of a place. It hovered in 97 of the 99 demo stays, for
  at most 4.5 s at a time, and in none of the calm ones. It never stood on
  the floor in the rain, and sheltered for up to 41.5 s at a stretch. It
  spent 43% of its time on its feet on the floor in the calm stays and 31%
  in the demo stays, and planted a median of 7 and 20 flags.
- All but one of its knockdowns, 9 in the calm stays and 42 in the demo
  stays, came while the spider was out, and it got up from every one.
- A crow came within 3 pitches of it as the crow flew in or out, before it
  looked again, 0.89 pitches at the closest, and while it hovered with
  nowhere to go, 0.15 pitches at the closest.
- With every event on the calm profile, an incoming event summoned the
  rescue beam in 197 of 200 stays, a median of 2.2 minutes after
  the hills left it and at most 8.0: Meltdown 50 times, Aquarium 45, Marquee
  and Explosion 35 each, Coins 22 and the next Tanks fight 10. The other 3,
  one fight's at three shapes, died in Falling. While it left for Falling
  too, the same stays ended a median of 2.1 minutes in, 30 of them as
  Falling began; 27 of those stayed through it, a median of 1.4 minutes
  longer and at most 4.5. It ran from the bars in 17 stays and was knocked
  down 14 times, all in Falling, and nothing else killed it.
- With the rolls as they fall, 239 spacelings got out of the 1,500 fights.
  Of the 199 with a winner in view, 44 drew the rescue beam, 19 a stowaway,
  36 a surrender, 18 a parting shot, 41 the rebuild and 41 no beam; of the
  40 without one, 18 drew the rescue beam and 22 no beam. All 63 that drew
  no beam were left on the clock. The five shapes fought the same 300 seeds,
  which roll alike at each, so those counts follow about 48 seeds' rolls.
  The longest visit took 83.7 s, within the 131 s bound.
- On the development workstation, one process at a time, 8 seeds at each
  shape, a tick of the idle clock took a median of 2–3 µs with no spaceling
  on it, and 9–15 µs with one, whether it stood, walked or flew. The slowest
  such tick took 0.08 ms, as it planted a flag. The contact capture it keeps
  from the fight added nothing measurable: timed alternately with a build
  without it, under another job's load, a tick with the spaceling took a
  median of 15–24 µs either way.

On sw-picade-2, a Pi 4 Picade at 1024×768 with the raster renderer at scale
1, eight Tanks fights were fought with a trial build that sends every
loser's spaceling out, thrown clear, and draws it no beam. Every fight left
a spaceling stranded, about 5.6–8.1 s after the blast, and the next fight's
beam lifted it out as its hills rose. Each spaceling was traced for 4 s from
when the hills left it, and three times on the idle clock. With it there,
loop CPU averaged 6.29 ms, with a 99th percentile of 8.36 ms and a slowest
loop of 10.1 ms, against 5.71 ms on the idle clock before the first fight.
No loop ran over 16.7 ms, and one of 5,731 refreshes was skipped. While the
hills withdrew and it flew up onto a digit, loop CPU averaged 8.70 ms, with
a slowest loop of 14.5 ms, and no refresh was skipped. As the next fight's
hills rose with its beam, loop CPU averaged 10.11 ms, against 9.99 ms for
the first fight's, with one loop of 1,680 over 16.7 ms and no refresh
skipped.

A survey of Falling took 40 fights' spacelings at each of 4:3, 5:3, 16:9
and portrait, and began Falling under each on its digit, and again on the
floor at 6 places evenly spread across the banks, following it until 3 s
after Falling ended, with the bars at each display's pace. In brackets, the
same survey with the bars at the room's old pull, 2.17 times as quick on the
cabinet, 1.95 times at 5:3, 1.88 times at 16:9 and 3.24 times in portrait:

- On its digit, all 159 took off as their blocks dropped away and hovered,
  for at most 10.3 s, and 15.7 s in portrait (4.5 s), and nothing struck
  them. All of them landed again once the bars had gone.
- Of the 954 on a bank, 25 had no bar come down where they stood (25) and
  375 ran and came through untouched (259). 343 were knocked down, 57 of
  them more than once, and got up (447 and 60). 211 were killed (222), from
  1.2 to 4.8 s into Falling, and 3.1 to 10.4 s in portrait (0.7 to 3.1 s):
  65, 40, 31 and 75 at 4:3, 5:3, 16:9 and portrait (55, 38, 35 and 94).
- Fewer were knocked down at every shape because what knocks a spaceling
  down, a change of 12 m/s in its velocity, is the world's and did not slow
  with the bars. Of the survivors at 4:3, 44 took a blow of that much (104),
  and at 5:3, 58 (109).
- What kills it goes with the bars' pace: a blow of 2.3 times what knocks
  it down on the cabinet, 2.57 times at 5:3, 2.66 times at 16:9 and 1.54
  times in portrait, the old pull's 5 times over each shape's factor. A bar
  strikes as hard against it as at the old pull on every display, but the
  spaceling runs at its own pace, so each case plays out anew: at 4:3, 10
  more died, and 19 of the 55 killed before were killed again.

An older survey, with the bars at the room's old pull, took 16 fights'
spacelings at each of five shapes, 4:1 among them, with Grass's switch on:

- Every one killed turned to dirt, 9 cells of it, and a grass seed took
  root in each.
- The same fights' spacelings stood on either bank 0.1, 0.25, 0.5 and 1
  pitch from the drain as Falling began, 640 in all, and 144 were killed.
  116 lay where the blow left them and turned to dirt, 9 cells of it, or 3
  or 6 where some of their three columns lay over the drain, and grass took
  root in all but the one with 3 cells. 27 went down the drain and left no
  dirt. The last still lay dead 3 s after Falling ended.
- On the development workstation, one process at a time under another job's
  load, 4 fights at each shape, a tick of Falling took a median of 41–58 µs
  with no spaceling, its bars falling in a world of their own, and 49–75 µs
  with the spaceling on its digit or the floor beside them in the arena,
  against 13–20 µs on the idle clock as it stood on its digit. The slowest
  took 0.79 ms, as it ran, against 0.19 ms with no spaceling.

On sw-picade-2, with the bars at the room's old pull, eight more Tanks
fights were fought with a trial build that, as above, sends every loser's
spaceling out, thrown clear, and draws it no beam, with Grass's switch on.
In each stay, Falling began as the spaceling stood on its digit, and again
once it stood on the floor, and each time it claimed the arena beside the
spaceling. Each was traced for 4 s, as was Falling twice before the first
fight, with no spaceling, and the idle clock twice. All eight on a digit
took off as their blocks dropped away, and landed once the bars had gone. Of
the eight on the floor, six ran, were knocked down once and got up, and two
were killed. One turned to dirt, 9 cells of it, where grass took root. The
grass lost its shoots in the next round's first Falling, and the rest of it
had died by the sixth round's. The other stood a third of a pitch from the
open drain as Falling began and left no dirt, most likely gone down the
drain. No loop ran over 16.7 ms, and no refresh was skipped. Beside the
spaceling, Falling's loops averaged 0.8–1.0 ms more than with none.

| 4 s traces | Loop CPU mean (ms) | 95th percentile (ms) | 99th percentile (ms) | Slowest (ms) | Loops over 16.7 ms | Refreshes skipped |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| The idle clock, 2 | 5.63 | 6.75 | 6.99 | 8.61 | 0 of 480 | 0 of 478 |
| Falling with no spaceling, 2 | 6.58 | 8.01 | 8.43 | 9.88 | 0 of 480 | 0 of 478 |
| Falling, the spaceling on its digit, 8 | 7.54 | 10.00 | 11.47 | 14.34 | 0 of 1,920 | 0 of 1,909 |
| Falling, the spaceling on the floor, 8 | 7.37 | 9.66 | 11.33 | 12.60 | 0 of 1,920 | 0 of 1,907 |

The run data stays local.

**Earlier captures.** These pictures predate the physical jetpack.
The same tests still follow the visitor through the events, although
the landings and walks can differ.

| | On a digit with its flag | Sheltering from the rain | Off the hills on its jetpack, planting its flag, walking the floor, sheltering, and in its beam, five or six times larger |
| --- | --- | --- | --- |
| 1024×768 | ![The clock with the hills gone, the spaceling a speck on top of the 2's lower left stroke beside its flag](screenshots/clock/tanks-1024x768-stranded-flag.png) | ![Rain falling on the clock and pooling on the floor around a rubber duck, the spaceling a speck sheltering in the 1, on top of its lower stroke under the upper one, its flag still on top of the 2](screenshots/clock/tanks-1024x768-stranded-rain.png) | ![The spaceling rising on its jetpack over the withdrawing hills, planting its flag on a digit block, walking the floor, standing on a block under another with rain water around it, then fading in its beam](screenshots/clock/tanks-1024x768-stranded-zoom.png) |
| 800×480 | ![The clock with the hills gone, the spaceling a speck on top of the 3 beside its flag](screenshots/clock/tanks-800x480-stranded-flag.png) | ![Rain falling on the clock and pooling on the floor around a rubber duck, the spaceling a speck sheltering in the 3, on top of its lower right stroke under the upper one, its flag still on top of the 3](screenshots/clock/tanks-800x480-stranded-rain.png) | ![The spaceling rising on its jetpack over the withdrawing hills, planting its flag on a digit block, walking the floor, standing on a block under another with rain water around it, then fading in its beam](screenshots/clock/tanks-800x480-stranded-zoom.png) |

Seed 9715 rolls alike for both sides: whichever tank loses, its spaceling is
thrown clear and draws no beam, so the hills leave it behind at both sizes. At
4:3 it plants its flag on top of the 2's lower left stroke and shelters on the
top of the 1's lower stroke, under its upper one; at 5:3 it plants its flag on
top of the 3 and shelters on the top of the 3's lower right stroke, under its
upper one. The first picture shows it 4 s after it planted its flag, once the
hills have gone, and the second 14 s into the rain. Each strip shows it 0.2 s
after the hills begin to withdraw, half a second into planting its flag,
two-thirds of a second into a walk on the floor, 14 s into its shelter, and
0.83 s into the beam that comes when the minute turns 20 minutes after the
hills left it, each frame centered on the spaceling.
`SPACEWARS_TANKS_ARTIFACTS=<dir> cargo test --locked --profile ci -p
engine-client tanks_the_hills_leave_a_spaceling` regenerates all six.

| | Running from Falling's bars | Killed by one | Grass on its dirt | Stopped as the bars begin, running, clear of them; then running, the blow, lying dead, turning to dirt, and grass, five or six times larger |
| --- | --- | --- | --- | --- |
| 1024×768 | ![Falling's bars coming down across the clock, the drain open between the floor's two banks, the spaceling a speck running along the right bank](screenshots/clock/tanks-1024x768-stranded-dodge.png) | ![Falling's bars coming down onto both banks, the spaceling a speck under a bar on the left bank](screenshots/clock/tanks-1024x768-stranded-clobbered.png) | ![The clock whole again, a tuft of grass on the floor at the left](screenshots/clock/tanks-1024x768-stranded-grass.png) | ![The spaceling standing on the floor, running, standing clear as the bars come down; then running, under a bar as it comes down, lying dulled on the floor beside a bar, fading to the color of earth over a patch of dirt, and a green tuft of grass on the dirt](screenshots/clock/tanks-1024x768-stranded-falling-zoom.png) |
| 800×480 | ![Falling's bars coming down across the clock, the drain open between the floor's two banks, the spaceling a speck on the right bank](screenshots/clock/tanks-800x480-stranded-dodge.png) | ![Falling's bars piled on both banks, the spaceling under those at the right](screenshots/clock/tanks-800x480-stranded-clobbered.png) | ![The clock whole again, a tuft of grass on the floor at the right](screenshots/clock/tanks-800x480-stranded-grass.png) | ![The spaceling standing on the floor, running, standing clear among the fallen bars; then running, under a bar as it comes down, lying dulled under the bars, fading to the color of earth over a patch of dirt, and a green tuft of grass on the dirt](screenshots/clock/tanks-800x480-stranded-falling-zoom.png) |

In the original captures of seed 9715, Falling began as the spaceling set out on
its sixth walk on the floor at 4:3 and its fourth at 5:3. The first picture
shows it half a second into its run, and it came through untouched. In a run
of the same fight, Falling began 1.25 s into its first walk at 4:3 and its
seventh at 5:3. The second picture shows the moment a bar came down on it
and killed it, and the third the grass on its dirt about 20 s after its
remains had gone. Each strip shows the first run a tenth of a second in, its
walk stopped, half a second into its run, and half a second after it stood
clear, then the second run a fifth of a second into its run, at the blow,
half a second after it, halfway through its turning to dirt, and the grass,
each frame centered on the spaceling or on where it lay.

With physical flight the replay starts Falling at the beginning of walk
two at 4:3 and 1.25 s into walk eight at 5:3 for the escape. For the
fatal encounters it starts 1.25 s into walks six and three respectively.
`SPACEWARS_TANKS_ARTIFACTS=<dir> cargo test --locked --profile ci -p
engine-client tanks_a_spaceling_left_on_the_clock` regenerates all eight.

### Cell swaps

**Cell Swap** occasionally exchanges the lit cells across the clock face. A
seeded choice selects a random permutation, pairs across the horizontal
centerline, or pairs across the vertical centerline. Mirrored partners must both
be occupied; unmatched cells stay in place. A mirror with no partners falls back
to a shuffle. Curved paths stay inside the digit face and finish at the exchanged
positions. With an unchanged reading the event ends there after 60 simulation
ticks (one second). Colon, AM/PM, date, scenery and the floor keep their normal
behavior. The animation adds no physics bodies and preserves an existing duck
visit; the crow withdraws from moving digit perches.

A reading change updates authoritative time immediately without restarting the
paths or starting Digit Slide. At the end of the exchange, obsolete cells fade
out and new cells brighten over 15 ticks; unchanged cells remain lit. Further
corrections retarget from the current brightness and replace the pending target.
They can extend the fade only until tick 90 (1.5 seconds after admission), so
there is no queue of old clock faces. Seconds-only updates do not restart either
phase. Pause freezes progress while accepting the latest reading. Font changes
follow the existing deferral until completion. Cancellation and resize restore
the latest reading using the existing event cleanup path.

Use **Cell Swap** in launcher settings or the pause menu's Settings, press its
**Play** on the Events page, or run
`spacewars-cli clock trigger cell-swap`. The saved `clock.events.cell_swap`
switch defaults to On when missing; an existing Off profile remains Off. Manual
previews work with the switch disabled. Next Event honors the switch. The event
uses the shared periodic cadence and a 20-second reuse delay. The catalog reports
the maximum 90-tick envelope; an unchanged reading completes at tick 60.

`clock state` exposes `cell_swap` with the chosen pattern, original/latest digits,
elapsed ticks, movement progress in thousandths, participating cells and moving
cells. The top-level phase is `swapping` or `reconciling`. There are at most 216
cells (four 6×9 grids), one bounded permutation and two fixed opacity arrays.
Mapping allocates only at admission; stepping allocates no event-owned storage.
Tests bound the retained event state and permutation to 4 KiB and rendered
geometry to fewer than 1,600 primitives, including the ordinary frame and glow.
Future attached moss/digit-surface work (#223/#228) must carry attachment identity
through this mapping when that feature lands.

Local validation and screen captures are described in
[cell-swap validation](clock-cell-swap-validation.md).

### Exploding digits

Enable **Explosion** in scenario settings, press its **Play** in **Clock
Controls → Events**, or use Next Event. It participates in the existing periodic
mix; it does not create another timer. Missing saved switches default to On,
without changing the saved profile or other switches. Profile Off still prevents
automatic events, but explicit previews/triggers work even with Explosion Off.

A single smooth amber warning pulse precedes the release. Each lit digit cell
and AM/PM pixel gets seeded outward velocity and spin, then falls and bounces
in Rapier. The colon and date remain readable. This is a small debris event,
not a generalized blast/damage field, water conversion, or chain reaction.
The canopy stays decorative: upward launch speed is limited for headroom,
without adding an invisible ceiling collider.

At most **239 cells** exist (216 digit-grid cells plus 23 label pixels); Classic
uses at most 119. Standalone
events use four fixed floor/wall bodies and the existing center drain. With a
duck, the cells instead enter the run's arena beside the visit, which advances
once per tick. Debris can hit the duck and any resting residents; controller
ownership and motion continue. Departure and rejoining leave the debris in the
same world without duplicating bodies. The crow leaves when the digit perches
disappear.

At reformation, only the event's debris bodies are removed. Their last poses
become **fully opaque returning blocks**, not a fading overlay on a second face.
Each block eases into its own cell with the shortest settling rotation. The
ordinary clock takes over only once the return is complete. This is visual
choreography: returning blocks do not collide with or drag the duck.

If the time or format changes, unchanged cell destinations keep their existing
paths. Remaining blocks are assigned deterministically to the **latest** digit
and AM/PM cells, preferring the same block kind and then the nearest spare.
A denser reading grows extra blocks from existing debris; surplus blocks shrink
into nearby destinations. These visual slots are reused across further changes,
still capped at 239 (Classic needs at most 119), and never allocate replacement
physics bodies. Matching runs only on return entry or a changed digit/label,
not every frame or colon blink.
Destinations use the active font's actual cells for Classic, Matrix, Sans and
Serif. Pending font changes keep the existing post-effect handoff; reassembly
does not change the font-selection or rotation policy.

Mid-return changes start redirected paths at the current poses and use the
remaining portion of the original 2.6-second return window; they do not extend
the event indefinitely. Consequently, a correction immediately before completion
has a very short return. Pause freezes the blocks; changed readings are applied
to their paths on the next simulation tick. Standalone physics is already released
during reassembly. Preview replacement, resize, restart and normal completion all
release the batch without deleting a live duck.

`clock state` exposes `explosion.cells`, `live_cells`, `max_cells` and
`shared_arena`, alongside the ordinary event/phase/tick diagnostics. During
reformation, `cells` includes reused/growing/shrinking visual slots while
`live_cells` is zero. From idle:

```sh
spacewars-cli clock trigger explosion
spacewars-cli clock wait --event explosion --phase exploding --min-phase-tick 18
spacewars-cli screenshot /tmp/clock-explosion.png
spacewars-cli clock wait --lifecycle idle
```

Fixed-tick tests cover replay, six aspect ratios, both time formats, full-capacity
cleanup, paused reading changes, join/depart/rejoin, replacements, real cell–duck
contact and single stepping through the final event tick. A real-client workflow
covers launcher/live settings, paused state, recovery, persistence and restart.
Reassembly tests check opaque rendering without a duplicate face, exact one-to-one
destination coverage before cleanup, denser/sparser readings, midnight/noon and
format changes, shortest rotation, continuous mid-return retargeting, unchanged
paths, and the cell/deadline caps under repeated corrections. The display-free
production-renderer fixture covers Picade, HyperPixel and portrait, with early,
middle and late return frames plus a reading change during reassembly:

```sh
SPACEWARS_EXPLOSION_ARTIFACTS=/tmp/clock-explosion \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  clock_explosion_captures
```

**Historical device validation (2026-09-26, before #135's reassembly change):**
Fast-deployed the release client and matching
CLI to **sw-picade-2 only** (Pi 4, 1024×768, raster scale 2.0), restarting the app
without rebooting. Phase-aware captures caught an automatic duck sharing the
event: 54 debris bodies raised the existing arena from 4 to 58 bodies, then
reformation removed all 54 while the duck continued navigating. The recovery
health sample reported 60 FPS / 60 UPS, with no unexpected service restarts.
Existing Demo/Heavy Rain, 12-hour/date and 5% volume settings were preserved;
the only settings addition was `explosion = true`. These are smoke-test samples,
not a sustained performance benchmark.
A separate standalone burst used 66 cells plus four arena bodies, then returned
to zero bodies/colliders and a closed floor. Its in-burst sample reported
60 FPS / 60 UPS and a 0.337 ms mean / 0.690 ms p95 scenario step.

| Burst, sharing the duck's course | Debris bouncing on that course |
| --- | --- |
| ![Exploding Clock blocks on Picade](screenshots/clock/picade-explosion-burst-device.png) | ![Clock debris and duck on Picade](screenshots/clock/picade-explosion-bounce-device.png) |

Additional actual-device frames: [warning](screenshots/clock/picade-explosion-warning-device.png),
[reforming](screenshots/clock/picade-explosion-reforming-device.png) and
[recovered](screenshots/clock/picade-explosion-recovered-device.png).

### Coins

Enable **Coins** in scenario settings, press its **Play** in **Clock
Controls → Events**, or use Next Event. It joins the periodic mix like
Explosion, with the same 45-second reuse delay, and it is Explosion's batch
made of round pieces (`events::explosion::Debris`): the same cells, the same
cap of **239** (Classic at most 119) and the same return. Only the launch, the
shape and the drawing differ. Its room in the run's arena is Explosion's and
one body more, the magpie's, so the arena's capacity demonstrations do not
move. What Coins adds is a guest: once the coins lie still, a magpie comes for
them, and the coins it carries off are the return's shortfall.

| Phase | Ticks | What happens |
| --- | --- | --- |
| `minting` | 36 | Each lit cell and AM/PM pixel turns about its vertical axis where it stands: the cell's face until it is edge-on, a gold coin from then on. The dim anchors stay put. |
| `cascading` | 422 | The coins drop as round rigid bodies with a little seeded sideways jitter, so a column does not land as one stack, land dead and pile on the floor. |
| `gathering` | 2057 | The coins lie where they landed, live bodies still, and the magpie makes its trips: in from its home side, down beside the heap or onto it, a hop toward the top coin while its beak reaches none, a coin into its beak and out of view with it. Three or four coins go this way. |
| `reforming` | 158 | The pieces that remain fly home by Explosion's reassembly, squaring up from discs into cells on the way, a replacement for each coin the magpie kept grows from the nearest coin that remains, and the ordinary face takes over once they have arrived. |

The drain stays open, as it does for Falling and Explosion: a coin that rolls
into it drops out of view and flies home from below at the return. Closing it
would need a second standalone world and a second way for a duck to join,
because a player joins a standalone batch through the drain banks. Standalone,
the event steps a world of its own; beside a duck visit the coins enter the
run's arena, can hit the duck and any residents, and departure and rejoining
leave them in the same world without duplicating bodies. The crow leaves when
its perches turn to coins, and the spider never shares the arena with the
batch, exactly as for Explosion.

A coin is a disc, and discs do not pile the way blocks do: pieces that bounced
or kept their spin rolled off each other and off to the drain. So a coin lands
dead, with no bounce to speak of, all the sliding friction a contact can take,
and its spin damped away within a few ticks of landing, and the cascade is as
long as the slowest real layout needs. Measured with seeds 1 to 5 at 78 coins,
nine in ten coins still in view are below half a pitch a second (under half a
pixel a frame at the largest pitch) again, after they leave the face slower
than that and begin to fall, by tick **260** at 4:3, **231** at 800x480,
**327** at the 480x800 portrait, where the face is 28 pitches up and the fall
alone takes 3.5 s, and **237** at 4:1; up to 7 coins roll into the drain. The
0.25 strip is the exception: its face is 73 pitches up, and its coins are still
falling when the return begins, exactly as Explosion's debris is there.
`coins_tests::coins_come_to_rest_before_they_fly_home` holds these with half a
second to spare.

The magpie is the crow's kind of visitor: a bird on the crow's flight
controller (`events::explosion::magpie`) that reacts to the pile as it
actually lies. While it is in view it is a body in the world the coins lie
in, the batch's own or the arena it shares with a duck (#633), the same disc
as the crow's. The controller sets the body's velocity before each step and
the world moves it, so the bird sets down on whatever holds it up, pushes the
coins it meets and is pushed by them, and passes over the walls at the view's
edges, which hold only the coins in. It is quicker than the crow, at one and
a half times the controller's pace, since nothing between the frame and the
pile is in its way, and it flies low, four and a half pitches over the floor.
Each visit has a home side, chosen by its seed, that the bird comes from and
carries its coins to. A trip goes: in from home toward the floor beside the
heap, on the nearest level stretch of what holds a foot there, which is the
batch's own floor clear of the drain, or beside a duck the course the coins
fell onto, the top of a platform or the floor between, never over its pit;
the coin it has picked is one of the highest lying in view with such a
stretch beside it; down onto whatever holds it up near there, the floor, a
platform, the heap itself or the duck's door at the edge of the view; a
seeded look of 0.4 to 1.1 seconds; up to three hops
toward the coin while its beak cannot reach one,
each ending where something holds the bird up, or after twice a hop's time;
sixty ticks with its head down, the coin leaving the pile for its beak
thirty-three ticks in; and out toward home with the coin, which is gone with
it once the bird is out of view. Standing up on a heap, the bird is often
held higher than the coin it came for, so it takes that coin if its beak
reaches it, and otherwise the nearest coin its beak does. A hop that
something holds back pushes it at the hop's own pace and a little more,
instead of flinging it, and a bird moved off its coin before its beak closes
finds its feet again and reaches for what is in front of it. A coin that is
kicked, rolls off or goes down the
drain between being chosen and being reached is given up for another, from
wherever the bird is. The bird starts a trip only while the gathering has
room for it, estimated from the crossing distances at its cruising speed plus
a measured overhead, and it carries off at most four coins; inside the last
3.7 seconds it leaves whatever it was doing, and it would keep flying
through the return if it had to. It flies on the crow's controller at the
crow's pace at the room's pull, half as quick again as a crow, and its own
times are at that pace too (see [Crow visitor](#crow-visitor)). Measured with
seeds 1 to 12 at 4:3, 800×480, 480×800, 4:1 and 3:4, a trip takes **291 to
773 ticks**, the bird carries off **three or four coins** and gives up no
trip, and it is out of view **2.8 to 12.4 seconds** before the coins fly
home.

A taken coin leaves the world the tick it leaves the pile, so nothing can
kick it any more, and its surface retires as `taken`, a reason of its own in
the surface accounting. The coins left in the pile stay live bodies the whole
while, so a duck beside the pile still scatters them, and the magpie takes
them from wherever they come to rest. When the return begins the taken coins
leave the batch, and the reassembly's shortfall rule grows a replacement for
each from the nearest coin that remains, from nothing, never appearing at its
cell; a second after the return the face is pixel-identical to the ordinary
face, which the capture test holds. The bird is drawn over everything, as the
crow is, and the coin in its beak with it.

The pieces carry the cells' surfaces out and home as Explosion's blocks do.
The published footprint follows the drawn shape, which the surface contract
checks frame by frame: a round piece supports the square inside its disc, and a
turning piece only as much of its width as is drawn. A reading that changes
mid-return retargets without restarting trajectories, and a coin the drain took
is brought home like any other piece.

The drawing costs least while the pile is largest: a resting coin is one
circle primitive, and only the 36 minting ticks and the 90 return ticks draw
24-point outlines, which blend the square's radius into the disc's so that a
piece arriving home is already the cell it has become. The worst frame of the
whole event measures **330 draw primitives** across wide, 4:3, portrait and
the 0.25 strip, and it is the first minting frame, the face itself with its
glow; Explosion's bursts are held under 1000 and the clock's ceiling is 1800.

`clock state` exposes `coins.cells`, `live_cells`, `max_cells`,
`shared_arena` and `taken`, and the bird as `coins.magpie`: its `phase`
(`away`, `entering`, `flying`, `landed`, `hopping`, `taking`, `leaving`),
`phase_tick`, `position_milli`, `facing_right`, `home_right`, `target` (the
coin's place in the batch), `carrying`, `trips` and `abandoned`, alongside the
ordinary event/phase/tick diagnostics. From idle:

```sh
spacewars-cli clock trigger coins
spacewars-cli clock wait --event coins --phase cascading --min-phase-tick 106
spacewars-cli screenshot /tmp/clock-coins.png
spacewars-cli clock wait --event coins --phase gathering --min-phase-tick 240
spacewars-cli screenshot /tmp/clock-magpie.png
spacewars-cli clock wait --lifecycle idle
```

The pictures come from the production raster adapter through the real UI, by
a capture test that always runs a sample at 800×480, 1024×768 and 480×800 and
checks that the face a second after the return is pixel-identical to the
ordinary face with the same reading. Given a directory, it also writes the
stills, the control pages and every third frame of the 800×480 film:

```sh
SPACEWARS_COINS_ARTIFACTS=/tmp/clock-coins \
  cargo +1.89.0 test --locked --profile ci -p engine-client --bin engine-client ui_render_tests::coins
cd /tmp/clock-coins/film
ffmpeg -framerate 20 -i frame-%04d.png -vf "scale=400:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=64:stats_mode=full[p];[b][p]paletteuse=dither=none" -loop 0 ../coins-800x480.gif
```

| Edge-on, half-way through the turn | 0.9 s into the cascade |
| --- | --- |
| ![Every lit cell of 12:39 edge-on, a sliver of gold where each cell was](screenshots/clock/coins-800x480-minting.png) | ![The coins have left the digits and fall in the shapes they were lit in](screenshots/clock/coins-800x480-cascading.png) |

| The pile | Half-way home |
| --- | --- |
| ![Sixty-three coins piled on the floor either side of the drain, one going down it](screenshots/clock/coins-800x480-piled.png) | ![The pieces fly home from where they lay, square again before they arrive, with the replacements for the coins the magpie kept growing among them](screenshots/clock/coins-800x480-reforming.png) |

The magpie's first trip, in the same run:

| Landed by the heap | The coin in its beak | Off home with it |
| --- | --- | --- |
| ![The magpie on the floor beside the heap, looking at the top coin](screenshots/clock/coins-800x480-landed.png) | ![The magpie with its head down and a coin at the tip of its beak](screenshots/clock/coins-800x480-taking.png) | ![The magpie in the air with the coin, climbing toward the edge of the view](screenshots/clock/coins-800x480-carrying.png) |

![The whole event at 800×480, every third frame](screenshots/clock/coins-800x480.gif)

In the portrait view the face is 28 pitches up, and the pile gathers far
below it:

![The pile under the face in the 480×800 view](screenshots/clock/coins-480x800-piled.png)

The switch sits on the Events page of both menus under Digits, between Cell
Swap and Color Cycle, with its Play in the pause menu:

| Pause menu | Scenario Settings | Portrait |
| --- | --- | --- |
| ![Coins On, selected, between Cell Swap and Color Cycle on the pause Events page, its Play lit](screenshots/clock/coins-800x480-live-controls.png) | ![Coins On, selected, between Cell Swap and Color Cycle on the Events page of the launcher's Clock settings](screenshots/clock/coins-800x480-launcher-controls.png) | ![The Events page in the 480×800 view](screenshots/clock/coins-480x800-live-controls.png) |

`coins_tests` cover the cap and the batch's own identities, seeded replay at
six aspect ratios in both formats, the settle measurement above, the return
from where the pieces lie at full opacity with the replacements grown from
nothing, the shared arena's lifecycle and a real coin-duck contact. For the
magpie they cover its trips at every device layout (three or four coins, a
body in the coins' world while in view that moves in the air as its velocity
says, the coin in its beak drawn there, away before the return), a coin that
leaves the pile being chosen again, a gathering cut short by a resize or a
replacing preview with a coin in the beak, coins taken out of the shared
arena, the bird never below the floor through a retarget on the way down, and
its landings on a player's course held up by what is there, judged from
where the course, the coins and the duck's door lie and not from the bird's
contacts, never over the pit or inside a platform. The reassembly they share
keeps its tests under Explosion.

The event and its return were the first half of
[#581](https://github.com/aortez/space-wars/issues/581); the magpie is the
second.

### Crow visitor

Set **Crow** to **Varied**, **Shy**, or **Hardy** in Clock settings, or press Crow's **Play** in
**Pause → Settings → Events**. Next Event includes it in the normal enabled-event cycle.
Previewing a crow adds a visit, of one crow or now and then a flock, without
cancelling an active animation; previewing it again leaves the existing visit
and its deadline unchanged.
Choosing **Off** prevents future automatic admissions, not the current visit.
**Varied** is the default: 90% of visitors are rain-shy and 10% are hardy. **Shy**
forces the familiar water avoidance; **Hardy** forces the occasional tolerant
visitor. This is saved as `clock.crow_water_tolerance` independently of the
on/off switch. Each bird's seeded temperament lasts for its entire visit;
changing the setting affects the next visitor.

The crow flies in above the face, lands on an exposed lit block, pauses, and
occasionally hops along its row or flies to another digit. Only the topmost lit
block in each digit column is a perch; feet use the rendered block's actual top.
Time/format changes revalidate the target even while paused, without advancing
its position or age. Falling, Meltdown, Explosion, Coins, Digit Slide, Cell Swap
and Marquee withdraw the perches and make it depart. Color Cycle, Grass and Slot
Machine can coexist, as can a player or automatic duck, and Rain and Aquarium,
whose water each crow reads for itself: a shy crow that comes into a downpour
is soaked within seconds or turns back as it comes, and no crow stays once the
Aquarium's water covers the perches. The spider and Tanks wait for a visit to
end, and a visit waits for them. Resize/restart clears the visit. A hard
32.8-second envelope and one admitted visit at a time prevent lingering or
accumulating birds.

A visit holds up to four crows (#370). One admission in four brings a flock
(#371) of two, three or four crows, each size as likely, whether the schedule,
Preview or Next Event admits it; the rest bring one crow. The size is drawn
from the visit's seed by a stream of its own, so it changes nothing else the
visit or the Clock draws. Its crows come with it and share its identity, its
perches and its 32.8 seconds. Each has its member number, 0 to 3, which it
keeps when others leave, and its own body, flight, target, random stream,
temperament and wetness. The first crow draws from the visit's seed as a crow
alone always has, and each other crow from a seed of its own derived from it,
so a visit of one is the crow that has always come. **Shy** and **Hardy** hold
for every crow of a flock, and **Varied** draws each crow's own.

A flock comes in together from the side its first crow drew, in a loose line
led by the crow going furthest. Each crow is 2.4 pitches behind the one before
it and, where the canopy leaves room, up to 0.9 pitches higher in a lane of
its own, and none overtakes another on the way in. Coming from further back
gives a crow no more time: each has its eight-second approach from the
visit's start. From then on each crow goes its own way. It chooses its own
perches, hops and ground excursion, reads the water for itself, and leaves
when it is done, wet or out of time, while the others stay.

No crow chooses a perch or a spot on the ground within 1.6 pitches across of
where another crow of its visit is going or is, at any height: a crow's
silhouette is 1.47 pitches wide, and each climbs out of its spot and comes
down to it through the column above. A crow's body keeps that room until it
has gone, and a crow that has gone keeps none. The rule holds for a flock's
first perches, hops, flights and ground trips, and when a new reading, font
or event moves the perches. A perched crow whose other perches are all in
another's room stays and looks again, and a crow with nowhere to go leaves as
a crow alone would. The crows do not meet as bodies: they pass in the air.
A crow keeps two pitches behind another cruising ahead of it in its lane,
the same way, and passes one slowing to come down, so crows cross briefly
but none flies in another's shadow.

A crow that is done leaves on its own, taking its body, and nothing replaces
it. The others go on, and every crow still there starts for home by the
25.4-second deadline. The visit ends when its last crow has gone: only then
does it let go of the arena and start the Crow cooldown, and until then it
blocks what a crow blocks and refuses another crow. Tests bring visits of a
known size with `ClockState::preview_crows`. The
[flock qualification](clock-crow-flock-validation.md) (#372) records flocks
beside each event and through the controls, pictures of them in software
and through the cabinets' GPU scene, and their cost and display timing on a
Pi 4 and a Pi 5 cabinet.

Flight uses a small Clock-local motion controller: gravity, drag, bounded lateral
steering and lift during visible wing downstrokes, with gliding gaps between
strokes. It sets the velocity of the crow's body before each step, and the
arena's world moves it. Strong strokes have a larger wing sweep; landing uses softer strokes.
It climbs above the face,
crosses, then brakes onto its chosen digit. Landing depends on position and speed;
travel no longer takes a fixed 100 ticks. Cruising height follows the digit size,
with room for the wings in wide layouts. Nearby hops retain their existing motion.

**A visit to a treetop.** With a [grove](#growing-an-evergreen) on the
Clock, try **Pause → Invite → Crow**. After its first look around on a
digit, the first crow of a visit checks for a tree. It chooses the nearest
upright tip it can reach through a gap in the lit digits, allowing room
for the other crows. A leading 1 at 18:34 can leave the left tree in
the open where a 2 at 22:34 closes the route.

The crow brakes early and rests on the wood itself. The tip must carry
live needles and still connect to the trunk. The bird faces into the
room, dips its head and flies home. On tall layouts the descent and
climb can use the rest of the same 32.8-second visit. A digit closing
the gap, a break anywhere below the tip or a slip sends it away. A
passing flake alone cannot hold it there.

![A crow looks down from the left evergreen as snow falls on the Clock.](screenshots/clock/crow-treetop.png)

The upright tip took the bird's weight in six test landings on the
established 4:3 tree, centered or 0.19 m off center at 0.5, 3 and 8 m/s.
All 15 landings farther out on side branches broke a joint, even at
the lowest speed. That is why the crow only aims for the main stem.

After the first storm on seed 42, each of the four layouts below
received 12 visits from 18:34 through 18:45. The check advanced the
minute between visits and cycled through one, two, three and four
birds. The first crow landed on a tree on all 48 visits. No further
joints broke. To capture a landing during snow, set
`SPACEWARS_CLOCK_ARTIFACTS` to a directory and run
`cargo test --locked --profile ci -p engine-client --bin engine-client -- both_adapters_draw_a_crow_resting_on_the_snowy_tree`.

When it passes up the trees, about one in five eligible visits includes a ground
excursion: descend through a clear lane beside the digits, peck twice,
then climb and fly away. The choice is made once per visit; pecking ends that
visit. Time and clearance checks skip unsuitable trips, especially in narrow
layouts. Custom duck courses and moving floor panels are excluded. Losing level
support during pecking also prompts departure.

Landing choices reject water deeper than the bird tolerates. Shy visitors avoid
puddles at their feet and ground landings in spray. Hardy visitors accept puddles
up to 0.85 cell pitches deep, so they can land and hop through water pooled on
digit tops. They also accept spray, with ten times the spray tolerance (roughly
three seconds of full contact rather than 0.3 seconds). Deep water still prompts immediate
departure; sustained local spray eventually makes either visitor leave,
while a brief splash can dry away. These queries read the existing pools and
falling water without consuming it or adding collisions. Rain's presence alone
does not make the bird flee. See the [ground and water study](design/crow-ground-water.md)
for the behavior rules, paired simulation checks, and native preview.

While it visits, each crow is a body in the run's arena (#633): a disc as
wide as a lit cell whose bottom is its feet, held upright. Its visit holds the
arena's `crow` claim. Its controller brings the pull it flies against, so
the world's gravity does not act on it. The visit brings a
fixed perch on top of each of the at most 24 exposed digit columns, placed
where the face draws that column's top lit cell before each step and solid
for whatever meets it, as that cell would be, though it holds a crow only
from above: a crow beside or under it, knocked off its spot or under a cell
the face has just lit, flies up through it as through the column's other
cells, while the perch still holds a crow standing on it. The floor
under it is the one the arena keeps, or a visit's course. It lands when its
feet are down on its spot and something
holds it up. It meets the duck, the fixture's balls and the panels as bodies, though
not the other crows of its visit, and a push that knocks it off its spot
counts as an escape. It passes
over the walls at the view's edges, which hold everything else in view, and
it displaces no water. Its room in the arena is kept for it, so it comes
beside a full arena and no other claim is refused because it is about. The
duel refuses it, and like the spider it is refused while the residents do not
fit the view ([arena](#sharing-the-runs-physics-arena)). Seeded choices and fixed-tick
motion replay exactly, including wing phase. The 32.8-second visit includes
up to 7.5 seconds for departure; a failed 11.9-second approach also prompts
departure. Moving-obstacle avoidance and player control remain future work. See the [flight study](design/crow-flight.md) for the motion
model, comparison gallery and reproduction steps.

**At the room's pull.** A crow flies against the room's 18 m/s². Its flight
was made against 10 pitches a second squared, 40 m/s², and keeps its shape,
slowed as a fall is, by sqrt(40 / 18), 1.49: its speeds and rates go as
`flight::PACE`, 0.67, and its times, its visit's among them, as one over it.
Its soaking and drying are the rain's, and keep the world's time. Over seeds
0 to 11 on the cabinet, the HyperPixel and portrait, a crow first perches 3.2
to 6.1 s into its visit, starts home at 25.4 s unless it has pecked on the
ground, and has gone 27.2 to 31.5 s in, cruising at 50 m/s. The magpie flies
on the same controller at the same pace. The crow at the chess board, drawn
at a pitch of the board's, flies on it at the pace of its size ([The crow at
the board](#the-crow-at-the-board)).

`clock state` exposes the visit's crows separately from the timed
`event_kind`. `crows` lists each crow that has not left, in order of its
`member`, with the visit ID,
phase (`entering`, `perched`, `pecking`, `hopping`, `flying`, `leaving`), phase/age ticks,
position, facing, target `[digit slot, column, row]`, hop and support-loss counts.
On the approach to a tree and while perched there, `treetop_body`
identifies the wood carrying the tip. Both the digit and ground targets
are empty then. Look for `phase` equal to `perched` together with
`treetop_body` to distinguish a landing from a flyby.
It also reports the resolved `water_tolerance`, ground target/visits, pecks,
wet departures and `wetness_milli` (the fraction of that bird's spray tolerance used).
`crow` is the first of them, for readers that know of one crow, and is absent
only when no crow remains. Payloads older than schema 31 have no `crows` and
no `member`, and their `crow` is the visit's one crow. Text `clock state`
prints a line for each crow.
The catalog's `blocked_by_crow` identifies a duplicate admission. While crows
visit, the guarded `clock trigger crow` is refused with `action-unavailable`
and "A crow is already visiting; wait for departure", and the refusal's Clock
state lists the crows still there. From idle:

```sh
spacewars-cli clock trigger crow
spacewars-cli clock wait --event crow --phase perched --timeout 10s
spacewars-cli screenshot /tmp/clock-crow.png
```

With `--event crow`, an optional `--event-id` matches its stable **visit ID**,
even if a later timed animation increments the global admission counter. A
wait for a phase and a minimum phase tick matches when one crow of the visit
meets all of it, never one crow's phase with another's tick.
As with other events, the guarded CLI trigger requires idle/unpaused gameplay;
menu Preview or Next Event can add a crow during an existing animation.

Headless captures use the production raster path and native text overlay, not
device screenshots. The fixture also exports SVGs and covers portrait, flight,
hopping, departure, Rain and player-duck coexistence:

```sh
SPACEWARS_CROW_ARTIFACTS=/tmp/clock-crow \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  clock_crow_renders
```

| Picade-sized hop | HyperPixel-sized perch |
| --- | --- |
| ![Crow hopping above Clock digits](screenshots/clock/picade-crow-hopping.png) | ![Crow perched on a Clock digit](screenshots/clock/hyperpixel-crow-perched.png) |

**Device validation (2026-09-25):** Fast-deployed the matching release client/CLI
to **sw-picade-2 only** (Pi 4, 1024×768, raster scale 2.0), without rebooting.
Phase-aware captures verified entering, perched and hopping states, plus the
same crow visit during Heavy Rain. A later automatic visit reported one
support-loss escape and entered `leaving` during Meltdown. The kiosk remained
on the new PID with no unexpected service restarts; live status returned
60 FPS / 60 UPS during rain and at the final health check. The near-perch sample
following screenshot capture was 57.5 FPS / 59.5 UPS, not a sustained benchmark.
Existing Demo/Heavy Rain, 12-hour/date and 5% volume settings were preserved;
the only saved-settings addition was `crow = true`.

Actual device captures: [flight](screenshots/clock/picade-crow-flight-device.png),
[perched](screenshots/clock/picade-crow-perched-device.png),
[hopping](screenshots/clock/picade-crow-hopping-device.png), and
[rain](screenshots/clock/picade-crow-rain-device.png).

### Spider visitor

Set **Spider** on or off in Clock settings, or press Spider's **Play** in
**Pause → Settings → Events**. Next Event includes it in the normal enabled-event
cycle. Previewing a spider adds one visitor; previewing it again, or asking
for one while an event the spider would not keep live is running, reports why
and changes nothing. Choosing **Off** prevents future automatic admissions, not
the current visit. The switch is saved with the other event switches, and older
settings files default it to On.

The spider comes in on a line from a beam above the hatch in the canopy,
lets itself down past the digits to just under them, shoots a line to the
underside of the nearest digit by the hatch and swings in under it, climbs
up and crawls round the digit, upward where the way is clear. From under a
cell it ties a line at its feet, lets some out and drops to hang and swing
on it, then climbs back; from the top of one digit it may cross to the
other digit by the hatch on a line, swinging across. When its own reckoning
of the way out says it is time, it crawls round to a top or a side with sky
above it, shoots a line straight up to the ceiling, or to the beam through
the hatch, climbs it, crawls along the ceiling to the hatch, up through it,
and out of the view on a line to the beam. Every move is one of
[the mechanic's](clock-spider-mechanics.md) intents on
[the spider's physical body](#the-spider-on-the-digits): nothing is moved by
hand, and there is one line at a time, so nothing is left behind.

The visit is seeded and replays exactly. Where it ties its line is planned
from the published surfaces, by the cells' drawn boxes: a crossing is shot
only when the straight line to its mark passes no other cell, and a shot up
on the way out only when the cell it would come to is the one the body
meets on the way and is not a pocket, a cell whose row the spider could get
round neither end of. The arena's own ray has the last word, and a shot that
still fails is tried elsewhere. The time keeps running and the digits change
normally: a digit retired from under the spider drops it, and it catches what
is within reach, or lands on the floor, walks under the nearest digit and
climbs it on a line. Flung onto a rail, it shoots a line to the digit beside
the rail and climbs that, once; from the ceiling it simply leaves.

The spider shares the arena with ducks (automatic, player, neural, and
visiting), crows (scripted flocks and Joust crows), Digit Slide, and Color
Cycle; every other event waits for it, and the spider itself waits for any
event it does not keep live, taking nothing over. While sharing the room, the
spider recoils up its silk when a duck or crow comes close while dangling,
skitters away along digits or course surfaces, and recovers cleanly off duck
courses; perched crows avoid landing directly on the spider, turn to eye it
nearby, and startle to another perch when it creeps too close. Those
compatibility rules live in one place, `spider::visit::compatible_event`, an
exhaustive match, so a new event kind has to say whether it may run beside the
spider before Clock compiles. The scheduler resumes after departure through the
ordinary 30-second reuse delay, with no backlog.

The visit's budget is **65 seconds** on the cabinet, entrance and exit
included, and its times go at the display's pace elsewhere: 58 seconds on the
HyperPixel and 97 in portrait. It starts leaving when the time left, less an
11-second reserve, is no more than its reckoning of the way out: 11 seconds
for the way round the digit, the climb to the ceiling at its reel's pace, and
the crawl along the ceiling to the hatch at its crawl speed. A visit still
inside 22 seconds past its budget is reported as
a **failed exit** for one tick and then taken away where it stands, which
the accounting counts apart from departures; the reuse delay runs either
way. Pause and zero-dt ticks freeze it. A resize cancels it, because its
frame is the old view's, and restarting or leaving Clock drops it with the
run. Resident balls and the arena's other owners are untouched throughout.

`clock state` exposes `spider` separately from the timed `event_kind`: visit
ID and seed, phase (`descending`, `crossing`, `climbing`, `crawling`,
`swinging`, `recovering`, `leaving`), phase, age and remaining ticks,
position, velocity and up vector in thousandths, the mechanic's mode
(`free`, `crawling`, `hanging`), what the legs hold and what the line is tied
to (a `surface` with its id and whether it is departing, a `rigid` body, a
`frame` part or the `floor`), whether a shot is on its way, the line's
length, counts of climbs, swings, falls and recoveries, the failed-exit flag
and the proxies in the arena. The catalog's `blocked_by_spider` names an
admission the spider rule refuses, in either direction. From idle:

```sh
spacewars-cli clock trigger spider
spacewars-cli clock wait --event spider --phase crawling --timeout 20s
spacewars-cli screenshot /tmp/clock-spider.png
```

The renderer draws the spider as a small eight-legged body with its back to
whatever it holds, its legs stepping as it crawls and trailing when it hangs,
its silk line and a shot on its way, and the hatch in the canopy while a
spider is in the arena, on the shared code-native path of the raster and
vector adapters. The time stays legible: the way out goes up through the
canopy, not through the digits.

[Spider visit qualification](#spider-visit-qualification-2026-11-01) under
Verification records the route envelope over every view and font, what the
tests prove, the caps and the benchmarks; `./benchmark-clock.sh --cases
spider` measures one visit per cycle in the headless client.

The pictures come from the client's own renderer, through a capture test
that always runs a sample and writes every other frame when given a
directory:

```sh
SPACEWARS_SPIDER_VISIT_ARTIFACTS=/tmp/clock-spider-visit \
  cargo +1.89.0 test --locked --profile ci -p engine-client --bin engine-client spider_visit_renders
cd /tmp/clock-spider-visit/800x480
ffmpeg -framerate 30 -i frame-%04d.png -vf "scale=400:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=64:stats_mode=full[p];[b][p]paletteuse=dither=none" -loop 0 ../spider-visit.gif
```

| Down the line through the hatch | Round the digit |
| --- | --- |
| ![The spider lets itself down past the digits on a line from the beam above the hatch](screenshots/clock/spider-visit-descent.png) | ![The spider crawls round the 2 of 12:40](screenshots/clock/spider-visit-crawl.png) |

| Hanging and swinging under the digit | Up to the ceiling by the hatch |
| --- | --- |
| ![The spider hangs on a line from under the digit](screenshots/clock/spider-visit-swing.png) | ![The spider climbs its line to the ceiling beside the open hatch](screenshots/clock/spider-visit-exit.png) |

![The whole visit at 800×480, every other frame](screenshots/clock/spider-visit.gif)

In the portrait view the same seed drops the spider three pitches under the
2, the most a swing lets out, so a drop looks alike in a tall view and a
wide one:

![The spider hangs three pitches under the 2 in the 480×800 view](screenshots/clock/spider-visit-portrait.png)

On `sw-picade` (Pi 4, 1024×768, the cabinet's Classic 24-hour face), from
the [qualification's](#spider-visit-qualification-2026-11-01) second visit:

| Hanging on its line under the 9 | Crawling under the 9's bottom row |
| --- | --- |
| ![The spider hangs on a line from the 9's lowest cell on the Picade](screenshots/clock/picade-spider-hanging-device.png) | ![The spider crawls under the 9's bottom row on the Picade](screenshots/clock/picade-spider-crawling-device.png) |

### Chess board (#405)

A crow and a duck are to play a slow game of chess below the digits (#374).
The Clock can stage their board and bring both birds. It finds the board a
place. The duck walks in with the board packed in its case and sets it down,
while the crow flies in to its seat on the other side. The board is set up
from the match in hand and shows the moves the birds play. Each bird leans
over the board for its own moves, and its piece moves only once it leans all
the way from its seat. Then the board is packed up again, the crow flies out,
and the duck carries the case out. A visit lasts ten minutes at most, and
ends early once the game is over or a player would join. Each match draws
how strongly each bird plays
([How well the birds play](#how-well-the-birds-play)). All the while the
visit checks its stage, and ends or packs up when the floor goes from under
it or something comes to stand on it. A visit is the Clock's `chess` event
([When the birds come](#when-the-birds-come)), and `clock state` says how it
is going and how the last one went
([Seeing the board in the real client](#seeing-the-board-in-the-real-client)).

![The duck with the board's case at 800×480: coming with it, setting it down, picking it up, turning with it, going, and passing through its door](screenshots/clock/chess-duck-carrying-800x480.png)

![The crow at 800×480: passing behind the frame, flying in, coming down at its seat, and flying out](screenshots/clock/chess-crow-flying-800x480.png)

![The board at 800×480, with the birds at their seats: the case set down, the board opening and half set, the duck leaning all the way over the set board with the pawn it picked up and the pawn's square marked, the duck's move and the crow's, and the board half cleared and folding](screenshots/clock/chess-board-visit-800x480.png)

#### When the birds come

A visit to the board is the `chess` event. Its switch, **Chess**, is on the
**Visitors** page and is on by default. Calm and Demo pick it as they pick
any other event. **Play** and `spacewars-cli clock trigger chess` start it
under Off and with the switch off too, and **Next** does while the switch is
on.

- **The birds have the scene to themselves.** They come only when nothing
  else is there: no event under way, no duck's visit or player's duck, no
  crows, no spider and no stranded spaceling. Before anything changes, the
  visit looks for its [stage](#where-the-board-stands) and for room in the
  arena. A visit the schedule cannot bring changes nothing, and one that is
  asked for is told why, as "Chess waits for the crow to leave" or "No safe
  space for this event". The schedule leaves Chess out while a visit would
  be turned away, and looks again each second and whenever a visitor or an
  event comes or goes. `clock state` keeps the last visit the Clock turned
  away, with the reason and the tick: one **Play** asked for, or one the
  schedule picked before it had seen that the birds could not come.
  `clock trigger` is turned away before it reaches the Clock, and fails with
  the reason instead.
- **The visit holds the event slot** from its admission until its board and
  both birds have gone, as Tanks does. Nothing else starts meanwhile, a
  player's duck and a visit of crows included. A preview is told "The birds
  are playing chess", or "The birds are packing up their chess board" once
  they are. Each entry of the state's `events` has `blocked_by_chess`
  meanwhile, and `clock trigger` fails with `action-unavailable`. Then the
  2-second cooldown follows, as after any event, and Chess waits 120 s
  before the schedule picks it again.
- **Next** has the birds pack up, as they do 9 minutes 37 seconds in, and
  starts nothing until they have gone. A second Next while they pack up does
  no more. While another event is under way, Next goes past Chess, as it goes
  past the spider.
- **A player who would join** has the birds pack up as Next does, and is
  told "The birds are packing up their chess board". The player gets no duck
  while the birds are there. Once they and their board have gone, the
  player's next press brings one: nothing waits in a queue, and no player
  takes either bird over. A press while the birds pack up, for a player or
  for any other reason, does no more.
- **Switching Chess off** has the birds pack up. Setting the profile to Off
  brings no more visits and lets the one under way play on. A visit started
  while the switch is off stays through every other change of the settings.
- A resize ends the visit at once, a pause holds it, and a restart begins a
  new run, which has no match.
- The time and the date still change on the face while the birds are there,
  though no digit slides.

#### Where the board stands

`chess::stage` finds a stage before anything changes. A visit with no stage
is turned away, and leaves nothing behind.

- The board stands on the floor's own support, below the face. It is tried
  under the colon first, then a quarter of its side further to the left and
  to the right in turn, for as long as it stays below the face.
- It keeps clear of the AM/PM letters whether the time shows them or not, so
  that the stage does not move with the time's format.
- It is as tall as the room below the face allows, less a quarter of a pitch,
  and no wider than a third of the floor. It is never smaller than the least
  board whose pieces can be read
  ([Chess board drawing](chess-board.md#the-least-sizes)). A view that is a
  little short of room, such as a 16:9 window, gives up part of the gap below
  the face for that least board, down to a tenth of a pitch. Views wider than
  about 1.8 to 1 or narrower than about 0.56 to 1 have no room for it, and
  turn every visit away.
- Each bird has a room beside the board, 0.36 of the board's side wide and
  0.45 high, and a way in from the edge of the view on its side. The duck's
  way runs along the ground, which must support it all the way. The crow's
  runs through the air as far as the board. It begins 0.28 of the board's
  side above the ground, over whatever stands low on the floor, and is 0.40
  of the side tall, which is the room the crow needs to fly along it. The
  crow comes down out of it into its room. The duck takes the left side
  where it can, and the right otherwise.
- The board, the rooms and the ways must be clear of every body in the arena
  and in a world an event keeps apart, of every plant above the soil, and of
  water. Nothing is moved, flattened or bridged to make room. The floor is
  closed whenever the birds come, since they wait for every event and
  visitor, so no drain is open under the stage.
- The arena turns a visit away when it cannot take it, as when its resting
  residents do not fit the view since a resize.

| View | Board's side | A square on screen | Gap below the face |
| --- | --- | --- | --- |
| 800×480 | 90.1 units | 10.6 pixels | 5.9 units |
| 1024×768 | 112.4 units | 21.2 pixels | 4.7 units |
| 480×800 | 91.8 units | 18.0 pixels | 71.8 units |
| 1280×720 | 85.1 units | 15.0 pixels | 3.9 units |

At every one of these the pieces are the compact set. In the 480×800 view a
third of the floor limits the board, not the room below the face. In the
1280×720 view the crow's way on the right would pass within the gap kept
round the AM/PM letters, so there the duck takes the right side.

![The duck leaning over the board for its move, first with the pawn it picked up and the pawn's square marked, and then the crow for its own, in the four views](screenshots/clock/chess-board-views.png)

#### The visit

A visit has three bodies in the arena: the board's, the duck's and the
crow's. Its owner, `chess`, has room for those three bodies and their
colliders, which the arena keeps for it
([Sharing the run's physics arena](#sharing-the-runs-physics-arena)). The
board's body is fixed, and has the shape that is drawn: the case while it
stands packed on the ground, and the board's square while it is open. The
case the duck holds is no body.

| Phase | Lasts | What happens |
| --- | --- | --- |
| Arriving | 8.2 to 16.0 s | The door on the duck's side opens, and the duck walks in with the case held before it. Meanwhile the crow flies in over the frame on the other side and comes down at its seat. The duck sets the case down where the board is to stand, and steps back toward its seat. |
| Opening | 0.75 s | The case opens out into the board, as soon as the duck is clear of the board's place. |
| Placing | 2 s | The pieces of the match in hand come out one at a time: each player's from its own back rank outward, the king first, the two players in turn. The birds nod over them by turns. |
| Playing | Until the visit packs up, 9 min 37 s in at the latest | The board shows the birds' moves. A bird moves every three seconds, and its piece travels for half a second. Each bird leans over the board from a second before its own move until its piece has arrived. Once it leans all the way, the board marks the piece it reaches for and the square it goes to. |
| Clearing | 1.5 s | The pieces go back, the last out first. The birds nod over them by turns. |
| Closing | 0.75 s | The board folds back into its case. |
| Leaving | 8.1 to 13.8 s | The crow takes off and flies out the way it came. The duck steps up to the case, picks it up, turns with it and walks out through its door, which closes behind it. Then the visit lets go of the arena. |

A visit lasts ten minutes at most, from its admission until its board and
both birds have gone. Only time the Clock runs counts. The client does not
step a paused Clock, so a pause holds the visit as it is, a move on its way
included.

- **23 seconds to set up.** The board is set up and both birds are at their
  seats 10.9 to 18.8 s after the visit is admitted, in each of the four views
  above. A visit that is not ready to play 23 seconds in packs up and goes,
  having played nothing. The duck's walks take most of the time, and 23
  seconds are the ten they were made to fit at a duck's full pace, at the
  pace the duck keeps at the room's pull on the cabinet, 2.26 times as slow
  ([The duck at the board](#the-duck-at-the-board)).
- **Packing up by 9 minutes 37 seconds.** A visit still playing then packs
  up, which leaves 23 seconds to put the board away and go, for the same
  reason. That takes 10.4 to 16.1 s in each of the four views, a move on its
  way included. By then the birds have played 186 to 188 moves, if their game
  has gone on that long.
  No move is hurried for the time or begun after it, and no result is
  declared: the next visit goes on with the game.
- **A game that ends.** Once its last move has arrived, the birds take the
  result in for five seconds ([What the birds do](#what-the-birds-do)), or
  until 9 minutes 37 seconds if that comes first. Then they pack up and go
  early. The next visit starts a new match, in which the other bird plays
  White.
- **The end of the ten minutes.** A visit still in the scene then is over
  where it stands. Its board and birds leave the arena before the next step,
  and nothing else does.
- A visit that packs up while its board is being set up puts the board away
  from where it got to, and a duck still bringing the case turns and takes it
  away again. A move on its way arrives first. The crow flies out once the
  board is packed, from wherever it is: one still on its way in turns back in
  the air.
- A resize ends the visit at once, with its board and both its birds.
- In every case the match keeps every move it was given. The next visit sets
  the board out as the match stands, or starts a new match once the game has
  ended.
- The board is turned a quarter, so each bird's pieces start on its own side.
  The frame is lit along the side of the bird to move. While the pieces come
  out or go back, the board marks nothing.
- Whatever the board shows is of the game's current revision.

The board is drawn on the floor's layer, in front of the plants. The
spotlights do not warm that layer, so the board keeps the colours its pieces
were qualified in. The duck is drawn in front of the board and of the case it
holds, on the layer a visiting duck is drawn on. The crow is drawn on the
visiting crows' layer: in front of the board, and behind the frame it flies
in over.

#### A move and its bird

The bird to move knows its move a second before the end of its turn, and
leans over the board for it. Ten ticks later it leans all the way, its bill at
the board's frame. The board then marks the piece it reaches for and the
square it goes to, with the board's tints for a piece picked up
([Chess board drawing](chess-board.md#what-a-host-does)). At the end of the
turn the piece sets off, the marks of the last move take their place, and the
bird leans until the piece has arrived.

Play goes on only while both birds are at their seats. A crow knocked off its
seat, or a bird not yet at its seat when play begins, holds the turn and its
search where they are, and the board marks nothing. Once the bird is back and
leans all the way again, it plays the move it reached for. So no piece moves
without its bird, and a turn is longer by the time its bird was away. A crow
that cannot come down at its seat again is late after six seconds, and the
visit packs up.

#### How well the birds play

Each match draws how strongly each bird plays when it begins, from the
match's seed. So the birds play as strongly at every visit to the same game,
and the next game draws again. A bird's search looks at 1,000 to 100,000
positions a move. The number is drawn in tenths of a tenfold around Normal's
10,000, close to a normal distribution with a standard deviation of half a
tenfold, and held within those ends, two standard deviations either side.
About 3% of the draws fall at each end. Against Stockfish, 1,000 positions a
move played like 1175, 10,000 like 1405 and 100,000 like 1725
([the engine's levels](../crates/engine-chess/REFERENCE.md#the-levels-and-a-players-settings)).
The margin within which the seed chooses between good moves narrows from 40
centipawns to 20 as the positions grow, and every bird's search keeps Normal's
table of 1 MiB. `positions` in the match's state names each bird's
([Seeing the board in the real client](#seeing-the-board-in-the-real-client)).

The bird to move searches on a thread of its own, 4,000 positions a frame, so
the strongest bird's move is ready 26 frames into its turn and Normal's
three, long before the bird reaches for its piece a second before the end of
the turn. Until then no tick waits for the search: each reads what the thread
has found so far and sets the next quota going. The tick at which the bird
reaches waits for every quota set going, so the move is the same on any
machine.

In 1,000 matches played as the Clock plays them, from the first match of runs
with seeds 0 to 999, the drawn strengths made the games shorter and fewer of
them drawn than Normal against Normal:

| | Normal against Normal | Drawn strengths |
| --- | --- | --- |
| Actions a game: median, 90th percentile, most | 150, 286, 503 | 114, 217, 474 |
| Games over within one visit | 69% | 86% |
| Games over within two | 98.5% | 99.3% |
| Games drawn | 12% | 6% |

Of the decisive games between birds of different strengths, the stronger
bird won 87%. It won 62% when the two were one or two tenths of a tenfold
apart, 88% when they were three to five apart, two to three times the
positions, and 99% when they were a tenfold apart or more. The closer the
birds, the longer the game: within two tenths of each other they played 153
actions at the median, and a tenfold or more apart, 82. White won 49% of the
decisive games.

#### Checks during the visit

The visit checks its stage against the scene each tick, before its birds
steer.

- **The floor under the duck.** The floor's slabs must still hold up the
  duck's way and its room, and the board's place until the duck carries the
  case out. Where they do not, the duck could neither stay nor take the board
  away. The visit is then over where it stands: its board and both birds
  leave the arena before the next step. Nothing of the Clock's opens the
  drain or takes the floor while the birds are there, since every event, a
  duck's visit and a player's duck wait for them, but the visit does not
  count on that.
- **The floor under the crow.** Where only the crow's room has lost its floor,
  the crow flies out at once, and the duck packs the board up and takes it
  away.
- **What stands on the stage.** Every half second the visit looks at the
  board's place and both rooms. It looks for any body but its own board and
  birds, in the arena or in a world that an event keeps apart, for the plants'
  tissue above the soil, and for water. Something found there at two looks in
  a row has the visit pack up, so a body that only passes through does not.
- **The duck's way out.** From the moment the duck goes for the case to take
  it away, the visit looks each tick between the duck and the edge of the
  view on its side: through its room, along its way and through the door. A
  body there that is not the visit's own, a ball that has rolled in and come
  to rest, say, would be pushed before the duck and out of the view, where
  there is no floor to hold it up. The visit is then over where it stands,
  and the body stays where it is.
- **A resize** ends the visit at once.

In every case the match keeps every move it was given, and only the visit's
own board and birds leave the arena. `chess::Visit::trouble` names what the
visit found: `Floor`, `CrowFloor` or `Taken`.

#### The duck at the board

`chess::duck` is the Clock's duck in another role. It has the visiting duck's
round body and silhouette, and walks with the visiting duck's actuator. A
duck's moves were made for a pull of 50 of its radii a second squared, at
which it walks at its full pace, a seventh of the view's width a second. At
another pull they keep their shape and slow as a fall does: its speeds go as
the square root of the pull, and its acceleration as the pull. At the room's
pull the duck at the board walks at 0.44 of its full pace on the cabinet,
0.55 on the HyperPixel, 0.33 in portrait and 0.59 at 1280×720, for its size
in each, and its walk in takes 7.4 to 13.8 s with its door's opening, where
it would take four to five seconds at its full pace. Nothing else of a duck's
visit comes with it: no course, no doors in the arena and no player.

- **Its size comes from the board.** Its body's radius is 0.077 of the
  board's side, the most that lets it sit within its room and lean as far as
  the board's frame. From its seat its bill reaches the inner edge of the
  frame when it leans all the way, so it never covers a square.
- **Its body is a disc in the arena**, in the visit's claim. Like a crow's it
  feels none of the world's gravity. Over the floor its controller brings the
  room's pull, and the floor holds it up. Beyond the edge of the view there is
  no floor, and there it walks level. Whatever it meets stops it, pushes it or
  is pushed by it, except on its way out with the case, where the visit ends
  before it meets anything. It is one of the arena's birds (`arena::BIRD`),
  so the walls at the edges of the view let it through.
- **Its door is drawn, and is no body.** It is the frame's wall on the
  duck's side, as tall as a visiting duck's door. It opens before the duck
  reaches it and closes behind it, and the duck keeps out of its way until it
  is open.
- **It sets the case down, and the case opens, only while the board's place
  is clear** of every other body. Where something has come to stand there
  since the stage was found, the duck takes the case away as it brought it.
- **Every walk has a time to be done in**: half as long again as it takes
  with nothing in the way, and two seconds more. A duck that is late on its
  way in turns back with the case. One that is late to its seat takes the
  board away again. One that is late to the case or on its way out, or whose
  body has fallen out of the scene, cannot take the board away: the visit is
  then over where it stands, and its duck and its board leave the arena at
  once. The match keeps its moves in every case.
- **Nobody takes it over.** It is not the Clock's visiting duck. A player who
  would join while the birds are there sends them home instead, and gets a
  duck of their own with a press once they have gone.

| View | The duck's radius | A pixel of its art on screen |
| --- | --- | --- |
| 800×480 | 6.9 units | 2.3 pixels |
| 1024×768 | 8.7 units | 4.6 pixels |
| 480×800 | 7.1 units | 3.9 pixels |
| 1280×720 | 6.6 units | 3.2 pixels |

#### The crow at the board

`chess::crow` is the Clock's crow in another role. It has a visiting crow's
body and silhouette, and the visiting crows' flight controller flies it.
Nothing else of a crows' visit comes with it. It has no perch on the face and
no errand there, and it is no member of a group. Neither the 25.4 seconds a
visiting crow stays nor the 32.8 a visit of crows may last applies to it: it
stays for as long as the visit to the board does, and no visit of crows is
started or started again to keep it there.

- **Its size comes from the board.** A visiting crow is drawn and flown at
  the pitch of the face's cells. This one's pitch is 0.215 of the board's
  side, the most that lets it come down within its room and lean from its
  seat as far as the board's frame. From its seat its bill reaches the inner
  edge of the frame when it leans all the way, so it never covers a square.
- **Its body is a visiting crow's disc in the arena**, in the visit's claim,
  with its bottom at the crow's feet. It feels none of the world's gravity:
  the controller brings the pull the crow flies against. Whatever it meets stops
  it, pushes it or is pushed by it. It is one of the arena's birds
  (`arena::BIRD`), so the walls at the edges of the view let it through.
- **It flies in along its way and comes down at its seat.** To leave it
  takes off, climbs back into its way and flies out as it came. Along the
  way its feet keep within a tenth of its pitch below the height it flies at
  and four tenths above. With its wing raised, all of it stays within its
  way and its room, short of the board, in every view a board fits.
- **Pushed from its seat, it steps back to it.** Knocked off its feet, it
  takes to the air and comes down at its seat again.
- **It flies at the pace of its size.** A crow's moves were made against 10
  of its pitches a second squared. Against the room's 18 m/s² a crow of the
  face's pitch makes them 1.49 times as slowly ([Crow
  visitor](#crow-visitor)). This one keeps their shape as a fall of its size
  does: its pace goes as the square root of the face's pitch over its own,
  so its flights take 1.35 times as long as they were made to at 800×480,
  1.69 at 1024×768, 2.28 at 480×800 and 1.27 at 1280×720, as the chess duck
  walks at the pace of its size. Its nods, the winner's hops and its lean
  keep the world's time.
- **Each flight has six seconds to be done in at the old pull**, about twice
  what it takes with nothing in the way, and as much longer as the crow is
  slower: 8.13 s at 800×480, 10.15 at 1024×768, 13.67 at 480×800 and 7.65
  at 1280×720. A crow that is late to its seat flies out again,
  and the visit packs up. So it does when the crow's body has left the scene
  some other way than the crow flies out. The duck takes the board away in
  both cases. A crow that is late on its way out leaves the arena where it
  is.
- **Nobody takes it over, and it is no crow of a visit of crows.** It is in
  neither `crow` nor `crows` of the Clock's state. No visit of crows comes
  while it is there, and no player joins.

| View | The crow's pitch | A visiting crow's | A pixel of its art on screen | It flies in for | It flies out for |
| --- | --- | --- | --- | --- | --- |
| 800×480 | 19.4 units | 23.5 units | 2.0 pixels | 3.65 s | 3.70 s |
| 1024×768 | 24.2 units | 18.8 units | 4.1 pixels | 3.95 s | 4.35 s |
| 480×800 | 19.7 units | 8.4 units | 3.5 pixels | 5.17 s | 5.25 s |
| 1280×720 | 18.3 units | 25.0 units | 2.9 pixels | 3.43 s | 3.57 s |

#### What the birds do

A bird at the board has one of nine poses, which `clock state` names:

| Pose | When | What the duck does | What the crow does |
| --- | --- | --- | --- |
| `arriving` | The visit is arriving | Walks in with the case, sets it down and steps back. It leans as it sets the case down. | Flies in and comes down at its seat. |
| `setting` | The board opens and the pieces come out | Nods over the board, once every half second. | Nods over the board between the duck's nods. |
| `waiting` | Between its moves | Sits upright. | Stands upright. |
| `moving` | From when it reaches for its piece, a second before its move, until the piece has arrived | Leans over the board. | Leans over the board. |
| `won` | The game has ended, and it won | Hops three times where it sits. | Hops three times where it stands, raising its wing at the top of each hop. |
| `lost` | The game has ended, and it lost | Leans over the board. | Hangs its head to the ground. |
| `drawn` | The game has ended in a draw | Nods once. | Nods once. |
| `packing` | The pieces go back and the board folds | Nods over the board. | Nods over the board between the duck's nods. |
| `leaving` | The visit is leaving | Steps up to the case, picks it up, turns with it and walks out. | Takes off and flies out. |

The leans, nods and hops are drawn, and move no body. Each bird's own
silhouette draws them. `render::duck::silhouette` takes how far the duck
leans and how high it hops, and `render::crow::silhouette` takes those and
the crow's wing. Both draw a visiting bird as before, with no lean and no
hop.

Known limits:

- A [stranded spaceling](#stranded-spaceling) keeps the birds away for the
  rest of its stay, which can last 20 minutes.
- A plant in the duck's way leaves it no way in. After Grass, shoots near
  both ends of the floor can keep the birds away for as long as they grow
  there.

#### Seeing the board in the real client

Start the client, and start Clock:

```sh
cargo run --release -p engine-client
# Choose Clock in the launcher and start it, then:
spacewars-cli clock trigger chess
spacewars-cli clock wait --event chess --phase playing --timeout 15s
spacewars-cli clock state
```

`clock trigger chess` brings a visit to an idle Clock, as **Play** on the
Chess row does, and Demo brings one six to ten seconds after it starts when
Chess is the only event switched on. Each visit goes on with the match the
last one left, or starts a new one once its game has ended, so a visit after
the first sets out a position that has been played into. The event slot
cools down for 2 seconds after a visit has gone, and
`clock wait --lifecycle idle` waits for that before the next is asked for.

`clock wait --event chess --phase NAME` waits for one of the visit's phases:
`arriving`, `opening`, `placing`, `playing`, `clearing`, `closing` or
`leaving` ([The visit](#the-visit)). The duck's event also opens, Rain
also clears, and the crows and the spider also leave, but a wait for the
chess event matches only the visit's phases. `--min-phase-tick` counts the
ticks since the phase began.

While a visit is there, `clock state` shows its claim, beside the floor the
arena keeps under it, and the visit with its birds. Then come the run's
match in hand, the last visit to have gone and the last one turned away,
which it shows between visits too. Here, in a 1280×720 window with the
client started with `--seed 809`, the second visit is playing, after Next
sent the first home, and **Play** was pressed on the Chess row while the
birds were there:

```text
Arena: 1 claims, 0 residents (at most 9 and 4); 4 bodies, 4 colliders, 0 joints (at most 289, 321, 1); floor 1 bodies
Arena claims: chess 3/3 bodies, 3/3 colliders
Chess visit #2: match 1, playing, phase tick=1511, actions=18, board=[-42543, -201600, 42543, -116515], ticks elapsed=1989 remaining=34011, ending=none
Chess visit #2 crow: plays White, waiting, position=[-57979, -201630], facing right=true, carrying=false
Chess visit #2 duck: plays Black, waiting, position=[60017, -195082], facing right=false, carrying=false
Chess run: visits=2; match 1: crow plays White, white to move, move 10, actions=18, last move=f6f5, result=none, positions crow=100000 duck=50119
Chess visit #1 left at tick 2771 after 2764 ticks: ending=next, cut short=no
Chess visit refused at tick 4884: busy
```

The birds are the visit's own, so they are listed under the visit, the crow
before the duck. The duck is in neither the visiting duck's state nor a
player's, and the crow in neither `crow` nor `crows`. The same holds for
`chess` in the state's JSON, where each of the visit's birds in the scene is
one of `actors`. A crow's position is its feet, and a duck's the middle of
its body. The visit's time and its ending are in `chess` too, and the rest is
in `chess_run`:

- **The visit's time.** `elapsed_ticks` counts the ticks since the visit was
  admitted, and `remaining_ticks` those left of its ten minutes. A pause
  holds both.
- **Why it goes.** `ending` is `none` until the visit begins to go, and then
  says why, as the table below does. It keeps the first reason, so a visit
  that packs up for Next and then runs out of time went for Next.
- **The match in hand**, `current_match`, stays as the last visit left it
  until the next. `last_move` is in UCI, as `e2e4` or `e7e8q`. `result` is
  `none` until the game has ended, and then names the winner, if there is
  one, and what decided it, as `white won by checkmate` or
  `drawn by stalemate`. `actions` counts the moves, claims and resignations
  the game has taken, so it and the match's number tell one position from
  another. `positions` names how many positions each bird's search looks at
  a move, as the match drew them when it began
  ([How well the birds play](#how-well-the-birds-play)).
- **The last departure**, `last_departure`, names the visit, the tick it left
  in, how long it stayed, its `ending`, and `cut_short`: why it ended where it
  stood, if it did, its board and birds taken from the arena at once.
- **The last refusal**, `last_refusal`, names the tick and the reason:
  `busy`, `player`, `duck`, `crow`, `spider`, `stranded`, `event`,
  `too-small`, `no-room`, or the arena's own, which the text shows as
  `arena capacity` and the JSON as `{"arena": "capacity"}`.

| Ending | Why the visit goes | How it goes |
| --- | --- | --- |
| `game-over` | Its game has ended, and the birds have taken the result in | Packs up |
| `play-stopped` | Play stopped before the game ended, or the match was no longer in hand | Packs up |
| `time-up` | It is still playing 9 minutes 37 seconds in | Packs up |
| `setup-late` | It is not ready to play 23 seconds in | Packs up |
| `taken` | Something has come to stand where the board or a bird must be, or in the duck's way out | Packs up, or takes the case away unopened, or ends where it stands |
| `crow-floor` | The floor has gone from under the crow's room | Packs up |
| `crow` | The crow is late to its seat, or has left the scene some other way | Packs up |
| `duck` | The duck is late, lost or stuck | Packs up or takes the case away, or ends where it stands |
| `floor` | The floor has gone from under the duck | Ends where it stands |
| `out-of-time` | It is still in the scene at the end of its ten minutes | Ends where it stands |
| `next` | Next sends the birds home | Packs up |
| `player` | A player presses to join | Packs up |
| `switched-off` | Chess is switched off | Packs up |
| `resized` | The view is resized | Ends where it stands |

`client_scenarios::clock::chess_tests` draws a visit at each of the four
views above, in the 12-hour format with the date shown, through the CPU
raster and the vector backends, and has the GPU scene prepare each frame. At
seventeen moments of the visit it checks that nothing differs from the same
Clock without a visit but the visit's own board or case, its birds and its
door, and that the frame's rail at the crow's edge of the view is as it was,
the crow behind it or not. With the board set, it checks that each empty
square shows its own colour and that a piece covers each square the players
start on. Once the first bird to move has picked its piece up, it checks the
same, but that the square the piece goes to is marked. Set
`SPACEWARS_CLOCK_ARTIFACTS=DIR` to keep each backend's PNG and
the vector backend's SVG. A visit adds at most 323 shapes for its board, 74
for its crow, 57 for its duck and 14 for an open door.

Three UI functional tests bring the birds through the real client's own
controls, and a fourth follows a match through it
([A match through the real client](#a-match-through-the-real-client-407)).
`clock::chess_play_pause_refusals_and_next_through_the_real_client`
runs on every pull request. With the events off, it presses **Play** on the
Chess row of the pause menu's Settings, and checks that the visit holds the arena alone
and that `clock trigger` is turned away for Rain and for Chess. Clock
Controls hold the visit still. **Play** on the Chess row again is turned away
and recorded as `busy`, and the menu says why and stays open. Back in
play, Next, pressed as a controller's right shoulder, has the birds pack up,
and a second Next while they do starts nothing. Once they have gone, the run has recorded the visit's departure, and the match
stays in hand. `clock::chess_schedule_switch_trigger_and_restart_through_the_real_client`
waits about 30 seconds, so it runs only in the full UI suite. It starts Demo
with Chess the only event switched on, and waits for the visit the schedule
brings to make its first move. Switching Chess off in Settings has the
birds pack up, and they leave once the Clock goes on. `clock trigger chess`
still brings a second visit, which sets out the match where the first left
it, and a restart clears the match and keeps Chess off.
`clock::chess_a_player_who_would_join_sends_the_birds_home_through_the_real_client`
waits about 16 seconds for the birds to set up and go, so it too runs only in
the full UI suite. With the events off, `clock trigger chess` brings the
birds. Once they play, a controller's North, a player's press to join, has
them pack up with the ending `player`, and a second press does no more. The
player gets no duck while the birds are there. Once they have gone, the run
has recorded that they went for the player, and the next press brings the
player's duck.

#### Interruptions and the busy contract (#407)

`chess::visit::tests::interruptions` comes between the birds and their game
at eleven moments of a visit: as they arrive, as the case opens, as the
pieces go out, while the first bird thinks, the tick before its action and
the tick after, with its move halfway to its square, two seconds into the
birds' taking in a fool's mate, as the pieces go back, as the board folds,
and as the duck carries the case out. At each moment it interrupts the
visit in seven ways:

- **A pause**, ten seconds of steps that take no time while the time of
  day, the date and the time's source change, holds everything. The visit,
  what `clock state` shows of it and the match stay as they were, and the
  visit then goes on as one that never paused.
- **The time changing** in ticks that move time changes nothing at the
  board. The test turns the date over at midnight, sets the time hours apart
  as a sync would, and makes it unknown for two seconds.
- **Switching Chess off, Next and a player who would join** have the birds
  pack up. If they are packing up already, the first reason stands.
- **A resize** takes the visit away at once.
- **A restart** begins a new run while the old one is still there, as the
  client makes it. The new run has no match and none of the old run's
  record, and plays its first match as it would with nothing before it. The
  old run's search goes on beside it and touches nothing of the new run's
  game.

After Chess is switched off, Next, a player's press or a resize, no more is
played, no player's duck comes, and the arena keeps nothing of the visit.
Nothing is played while the birds are away. The next visit goes on with the
match where its game stood, or begins the next match after the fool's mate.
It plays three more moves, the same three that the match plays with nothing
in its way.

`chess::visit::tests::busy` holds the busy contract between the birds and
every other visitor and event: while one is in the scene, the other waits.
The rivals are each event of the catalog, a visit of as many crows as can
come, and a player's duck.

- **With a rival in the scene**, a visit to the board is turned away
  however it is asked for, and changes nothing.
- **While the birds arrive, play and pack up**, each rival is asked for by
  a preview and by a trigger. It does not come, and the person who asked is
  told what the birds are doing. A player's press sends the birds home
  instead.
- **Once the birds have gone**, each rival can come again.

A new event kind does not compile until it says how it is seen and why the
birds wait for it, and it then joins the contract. A spaceling that a Tanks
fight left behind is checked in the stranded tests, since only a whole fight
leaves one.

#### Among the scenery (#407)

`chess::visit::tests::scenery` brings the birds among what stays in the
Clock's scene: soil, grass and moss, the arena fixture's balls and the drain.
The Clock keeps no hills, which come and go with the duel, and no wood.
Where a test has a twin, the twin is the same Clock without the visit.

- **Moss in the middle of the floor** moves the board aside, as grass does.
  The visit leaves the soil and the moss as the twin has them, and the moss
  goes on growing as the twin's does. Where only soil was, the arena puts its
  closed floor up for the birds and takes it away with them.
- **The fixture's balls**, the ordinary three or with the second owner's two,
  leave no room for the birds at any of the three qualified views. A visit is
  turned away and moves none of them.
- **A ball that rolls in from the crow's side** has the birds pack up once
  it comes into the crow's room, and nothing more is played. The ball keeps
  its identity and stays on the floor as it is drawn, and once the visit has
  gone it rolls on the way it bounced.
- **A ball that comes to rest in the duck's way out** ends the visit where it
  stands as the duck goes for the case, and the ball stays where it rested,
  as the twin's does. The duck would otherwise push it out of the view.
- **The drain opening under the board** ends the visit where it stands. The
  soil, the grass and the ball are as the twin's while the drain is open and
  once it has closed again.

Throughout, the arena steps once a tick and every owner keeps within its
claim. `chess::visit::tests` holds the duck to its way out on a stage of its
own as well: something in the door at the edge of the view or ahead of the
duck as it walks ends the visit, and something behind it does not.

#### A match through the real client (#407)

`clock::chess_a_match_over_visits_ends_with_its_run_and_saves_nothing_through_the_real_client`
follows one match through the client's own controls and `clock state`. It
takes about two minutes, too long for any scheduled run, so no CI run includes
it and it runs only on demand
([how](ci-performance.md#reproduce-locally)). The events are
off, so only `clock trigger chess` brings the birds, and Next, pressed as a
controller's right shoulder, sends them home.

- **Three visits** play the run's first match on, with three actions, then
  one, then two, so that each visit opens with the other side's move. Each
  sets out the match as the last left it. The same bird plays White, and each
  bird keeps the strength drawn for it and plays the color the match gives
  it.
- **Every state the test reads**, about one every 10 ms, is held to the
  match as it last saw it. An action comes only while the birds play, one at
  a time. Each is a legal move on a board that the test plays the moves on,
  and `clock state` shows the side to move and the move's number as that
  board has them. While the birds play, the visit has taken an action for
  each whole turn of play, its `phase_tick` divided by 180: three seconds of
  ticks that move time. Nothing is played as the birds arrive, set up or pack
  up, nor while they are away.
- **Leaving the Clock** ends its run, and the match with it. The next run has
  no match and no record of the last run's visits. From the same seed, its
  first visit sets out the same match from the start: the same bird plays
  White, each bird plays as strongly, and White opens with the same move.
- **Restarting the app** while the birds play ends the run too. The test ends
  the client without warning, as a power cut would, and starts it again on
  the same configuration. Its Clock has no match, and its first visit opens
  with the same move again.
- **Nothing is saved, and a person's saved game is left alone.** The client
  writes only under its configuration directory. Once the Clock has first
  started, nothing there changes through the three visits: every file stays
  byte for byte as it was, and none comes or goes. The test then keeps a
  person's unfinished game there, through the slot that standalone chess
  keeps it in (#399, #400). Through leaving the Clock, a visit, restarting
  the app and sending the birds home, that file and every other stays as it
  was, and the save keeps its inode and the time it was written. Nor does
  Clock chess read anything back: a restarted app starts the birds' match
  afresh, not from the person's game.

The rest of what #407 asks of a match would take a UI test too long, so
`scenario-clock`'s unit tests hold it:

- **The ten minutes.** A whole visit packs up 9 minutes 37 seconds in
  (`chess::tests::the_schedule_brings_the_birds_for_a_whole_visit_and_starts_nothing_else_until_they_have_gone`,
  which skips most of its play), and one still in the scene at ten minutes
  is over where it stands
  (`chess::visit::tests::a_visit_still_there_when_its_ten_minutes_are_up_is_over_where_it_stands`).
- **Results**, from set positions rather than wherever the search would take
  the game. In
  `chess::visit::tests::a_game_that_ends_sends_the_birds_away_early_and_the_next_visit_starts_a_new_match`
  Black mates as in the fool's mate. In
  `chess::visit::tests::each_bird_takes_the_end_of_the_game_as_it_went_for_it`
  each bird resigns a game, and another is drawn by a threefold claim. After
  each, the birds take the result in, pack up and go. After the mate and the
  draw, only the next visit starts a new match, in which the other bird plays
  White.
  `chess::tests::special_moves_claims_and_mates_stand_once_taken_and_are_never_taken_twice`
  plays a capture, castling, en passant, a promotion, a mate and a draw
  claim, with each visit ended just before the action and just after it.

#### Crowded boards, mates and draws in every view (#407)

A visit seldom comes to a crowded board, a mate or a draw by itself, so for
development a fixture starts the run's first match partway through a game.
`SPACEWARS_CLOCK_CHESS_FIXTURE` names it when the client starts:

- `middlegame`: a Ruy Lopez seventeen moves in, both kings castled and every
  piece still on the board, with Black to move.
- `mate`: the fool's mate but for its last move, which Black, to move, makes
  at once.
- `dead-draw`: White's king is in check from a bishop it can only take, which
  leaves a knight against a king, and the game drawn.

The birds play on from there. Only the run's first match starts from the
fixture, and the next starts from the standard position, as every match does
without one.

```sh
SPACEWARS_CLOCK_CHESS_FIXTURE=mate cargo run --release -p engine-client
# Choose Clock in the launcher and start it, then:
spacewars-cli clock trigger chess
```

`client_scenarios::clock::chess_tests::a_chess_visit_to_a_crowded_board_a_mate_and_a_draw_draws_on_both_render_paths`
brings the birds to each fixture's match in each of the four views, through
the CPU raster and the vector backends, and has the GPU scene prepare each
frame. The Clock reads 10:08 PM for the middlegame, 9:08 AM for the mate and
13:08, in the 24-hour format, for the draw, and the minute turns over while
the birds play. At each moment the test checks that nothing differs from the
same Clock without a visit but the visit's own places, and that the date line
is as it was, so the digits, AM/PM and the date read as they would. With the
board set out and both birds waiting, neither leans, each empty square shows
its own colour all over, and a piece covers much of each square the game has
one on. The bird whose move it is leans all the way over the board for it,
while the other stands back. Black mates, the crow's feet leave the ground at
the top of its hop, and the beaten duck leans over the board. The other game
is drawn as a dead position. Once the birds have gone, the view is as it
would have been. Set `SPACEWARS_CLOCK_ARTIFACTS=DIR` to keep each backend's
PNG. Castling, en passant and a promotion in motion are among the board's own
captures ([Chess board drawing](chess-board.md#fixtures-and-tests)).

![At 800×480: the middlegame's crowded board through the raster and the vector backends, the crow reaching over it for its move, and the crow's queen on its way to mate; the crow hopping with its wing raised over White's king, tipped over on a red square, through both backends, as the duck leans over the board; the duck's king taking the bishop, and the drawn board, both kings' squares marked, as both birds nod](screenshots/clock/chess-ends-800x480.png)

![The mate, the crow's wing raised over White's tipped king, and the dead draw, both kings' squares marked as the birds nod, in the 800×480, 1024×768, 480×800 and 1280×720 views](screenshots/clock/chess-ends-views.png)

Looked at one by one, the captures show:

- **The pieces** read as themselves in every view, the crowded board too. The
  CPU raster backend rounds each shape outward to whole pixels, so at 800×480
  its outlines and dark squares cover about half as many pixels again as the
  vector backend's, in the same colours. The cabinets, with the GPU at native
  scale, draw the GPU scene instead.
- **Whose move it is** shows three ways: the bar along the board's edge on
  the side to move, the last move's two squares, and the bird whose move it
  is leaning over the board while the other stands back.
- **A mate** tips the beaten king over on a red square. The crow hops, its
  wing raised at the top of each hop and its feet 4 pixels off the ground at
  800×480 and 8 at 1024×768, and the duck leans over the board.
- **A draw** marks both kings' squares, and both birds nod.
- **The date** is text the client draws over the scene, so it is not in these
  pixels. The [device captures](#on-the-cabinets-2026-11-28) show it with the
  board.

**A view with no room for a legible board**, wider than about 1.8 to 1 or
narrower than about 0.56 to 1 ([Where the board stands](#where-the-board-stands)),
turns the birds away, and says so. The Clock publishes Chess as having no
safe place, so `clock trigger chess` is turned away with "No safe space for
this event", and the schedule leaves Chess out. **Play** on the Chess row of
the pause menu's Settings is turned away with the same words, which the menu
shows under the rows, and the run records the visit as turned away for `too-small`.
`client_scenarios::clock::chess_tests::a_view_with_no_room_for_a_legible_board_turns_chess_away_and_says_so`
checks this at 2560×1080 and 1080×2340, and that nothing of a board, its
birds or a notice is drawn.

**A window less than 480 pixels high**, smaller than any cabinet's, still
has the birds. A board's legibility is judged in the view's own units, 480 of
them high, and not in the window's pixels, so such a window shows the same
visit as the view of its shape, only smaller. The board shrinks with
everything else, below the least board, even where its pieces can no longer
be read.
`client_scenarios::clock::chess_tests::a_window_smaller_than_any_cabinets_shows_the_visit_only_smaller`
follows a visit at 400×240 and 240×400, and checks that each is the same
scene as at 800×480 or 480×800, drawn through both backends and the GPU
scene.

#### On the cabinets (2026-11-28)

The trial build ran from `/tmp` on `spacewars.local` (HyperPixel, 800×480)
and `sw-picade-2` (Picade, 1024×768), with the events off and the 12-hour
format with the date shown. It came before a visit lasted two minutes, and a
development fixture of the time, since retired for `clock trigger chess`,
staged one visit after another. Both cabinets run the raster renderer, and a
round in the vector renderer followed. The run's records stay on the
workstation.

| HyperPixel, the crow's piece picked up in the first visit | Picade, the crow's piece picked up in the first visit |
| --- | --- |
| ![The crow leaning all the way over the board below the colon on the HyperPixel, the pawn it picked up and the square it goes to marked, the duck at the board's other side, with the date line and the AM letters](screenshots/clock/chess-board-hyperpixel-device.png) | ![The crow leaning all the way over the board below the colon on the Picade, the pawn it picked up and the square it goes to marked, the duck at the board's other side, with the date line and the AM letters](screenshots/clock/chess-board-picade-device.png) |

On the HyperPixel the crow plays Black in that run, and on the Picade White:
the two cabinets' Clocks have different seeds. The Picade's frame-rate overlay
is the cabinet's own setting. It reads low there because the trial took a
screenshot about every 140 ms. A screenshot is read back from the frame before
it is shown, which holds up that loop by about 10 ms on the HyperPixel and
43 ms on the Picade, so the traces below were taken with none.

In the raster renderer no refresh was skipped on either cabinet. From the
visit's claim to its release, each visit lasted 26.6 to 26.7 s on the
HyperPixel and 26.9 to 27.0 s on the Picade. On the HyperPixel its birds
began to play 8.0 s after it came and began to leave 21.3 s after it came. On
the Picade they did so at 8.2 s and 21.5 s. Each row is two traces of 240
loops: the idle Clock with no visit staged, the crow flying in and the duck
walking in through its open door, the board set and at rest, four seconds
from the first move, and four seconds from the moment the visit began to
leave, while the crow flies out and the duck picks the case up and sets off
with it.

| Cabinet | Renderer | Clock | Loop CPU: mean, 95th percentile, longest | Refreshes skipped |
| --- | --- | --- | --- | --- |
| HyperPixel | Raster | Idle | 1.51, 1.74, 1.96 ms | 0 |
| HyperPixel | Raster | Birds arriving | 1.71, 1.93, 2.20 ms | 0 |
| HyperPixel | Raster | Board set | 2.22, 2.48, 2.73 ms | 0 |
| HyperPixel | Raster | From a move | 2.21, 2.49, 2.68 ms | 0 |
| HyperPixel | Raster | Birds leaving | 1.72, 1.98, 2.15 ms | 0 |
| Picade | Raster | Idle | 5.67, 7.32, 8.28 ms | 0 |
| Picade | Raster | Birds arriving | 6.37, 8.17, 9.74 ms | 0 |
| Picade | Raster | Board set | 7.73, 9.92, 11.15 ms | 0 |
| Picade | Raster | From a move | 7.61, 9.89, 11.32 ms | 0 |
| Picade | Raster | Birds leaving | 6.35, 8.49, 9.67 ms | 0 |
| HyperPixel | Vector | Idle | 11.44, 12.17, 13.11 ms | 0 |
| HyperPixel | Vector | Birds arriving | 12.43, 13.76, 14.90 ms | 0 |
| HyperPixel | Vector | Board set | 13.39, 14.07, 15.69 ms | 0 |
| HyperPixel | Vector | From a move | 13.40, 14.08, 14.90 ms | 0 |
| HyperPixel | Vector | Birds leaving | 12.08, 13.17, 14.99 ms | 0 |

In the raster renderer the birds arriving cost about 0.2 ms of the loop on
the HyperPixel and 0.7 ms on the Picade, and about as much while they leave.
The visit with its board set costs about 0.7 ms on the HyperPixel and 2.1 ms
on the Picade. The visit's [checks](#checks-during-the-visit) are a small
part of that. On the workstation they take about 0.2 µs of a tick on
average, and 1.5 µs at a look, out of the 19 µs a tick that a visit costs in
all. In the vector renderer the HyperPixel still shows every refresh, though
its longest loop, 15.7 ms, comes close to the 16.7 ms between two.

The Picade's vector renderer does not keep up with the Clock even when it is
idle: it shows a frame every 33.5 ms on average. With the board set it shows
one every 39.8 ms. The two visits it traced lasted 26.9 s, as in the raster
renderer, but the two it took screenshots of lasted 28.8 and 28.9 s. Neither
cabinet runs that renderer.

In the raster renderer, four more visits on each cabinet met an event as the
first bird to move leaned all the way over its marked piece: two met Falling,
which opens the drain, and two met Rain, which takes the floor. When the trial
first looked, 0.2 s after asking for the event, each visit was over: its board
and both birds had gone, and the arena held no claim. The match kept every
move, and the next visit came once the event was over. Traced across the
event's start with no screenshot, no refresh was skipped on either cabinet,
and a visit's ordinary end, traced the same way, skipped none either.

| Cabinet | Event | Longest loop with the visit | Longest loop with none |
| --- | --- | --- | --- |
| HyperPixel | Falling | 2.63 ms | 2.27 ms |
| HyperPixel | Rain | 3.31 ms | 3.16 ms |
| Picade | Falling | 10.17 ms | 9.38 ms |
| Picade | Rain | 11.34 ms | 12.12 ms |

#### Whole visits on the cabinets (2026-11-28)

A later trial build ran whole visits on the same two cabinets, three on each,
from `/tmp` in the raster renderer, with the 12-hour format and the date
shown. A visit then lasted two minutes, and a bird moved every five seconds.
With the events off, `clock trigger chess` asked for two, one after the
other. Then, with Demo and Chess the only event switched on, the schedule
brought one 6.0 s after **Play** on the HyperPixel and 9.1 s after on the
Picade. The run's records stay on the workstation.

Each visit ran its whole course within its two minutes, and its ticks kept
time with the wall clock, at 59.98 to 59.99 a second. The birds began to play 8.0 to 8.3 s after
they came, and made 20 moves between them. The pieces began to go back 110.0
to 110.1 s in, when the time for play was up. The birds began to leave 112.3
to 112.4 s in, and were gone 117.6 to 117.9 s after they came. Each visit
recorded `time-up` and was not cut short. It stayed 7057 ticks on the
HyperPixel and 7060 on the Picade. The second visit asked for went on with
the first one's match, from move 11 to move 21. Once the scheduled visit had
gone, the slot cooled down, and nothing else came in the 15 s the trial went
on watching. The schedule set its next pick for two minutes after the birds
had left, when Chess's reuse delay ends.

The first visit asked for was traced at seven moments, 240 loops at each,
with nothing read from the Clock while a trace ran. The idle Clock is two
traces of 240 loops before it. No trace on either cabinet skipped a refresh.

| Cabinet | Clock | Loop CPU: mean, 95th percentile, longest | Refreshes skipped |
| --- | --- | --- | --- |
| HyperPixel | Idle | 1.50, 1.73, 1.89 ms | 0 |
| HyperPixel | Birds arriving, from 0.8 s | 1.74, 1.98, 3.12 ms | 0 |
| HyperPixel | Board set, from 0.4 s into play | 2.24, 2.50, 2.64 ms | 0 |
| HyperPixel | First move, from 5.0 s into play | 2.21, 2.45, 2.75 ms | 0 |
| HyperPixel | 60 s in | 2.20, 2.44, 2.64 ms | 0 |
| HyperPixel | 100 s in | 2.16, 2.41, 2.78 ms | 0 |
| HyperPixel | Packing up, from 109.8 s | 1.80, 2.19, 2.42 ms | 0 |
| Picade | Idle | 5.65, 7.34, 8.51 ms | 0 |
| Picade | Birds arriving, from 0.8 s | 6.11, 8.39, 14.64 ms | 0 |
| Picade | Board set, from 0.4 s into play | 7.76, 9.95, 11.07 ms | 0 |
| Picade | First move, from 5.0 s into play | 7.76, 9.75, 11.25 ms | 0 |
| Picade | 60 s in | 7.49, 9.63, 10.73 ms | 0 |
| Picade | 100 s in | 7.54, 9.83, 11.13 ms | 0 |
| Picade | Packing up, from 109.8 s | 6.70, 8.75, 9.75 ms | 0 |

A visit costs about as much 60 and 100 s in as with the board just set. The
longest loop while the birds arrived was, on each cabinet, one that spent
1.5 ms on the HyperPixel and 9.1 ms on the Picade swapping the frame's
buffers, about 2 s after the run's first visit came. No other traced loop
spent more than 1 ms there. The idle Clock's loop took 1.50 ms on average on
the HyperPixel and 5.65 ms on the Picade, against 1.51 and 5.67 ms in the
earlier trial, whose build did not yet look for the board's stage every
frame.

To fill in each entry's `blocked_by_arena`, the Clock looks every frame for
the place the board would stand, while no visit is there, and for room for
Tanks's fight. A test build of each look, timed over 20,000 calls in each of
the four views above, took these times a call, in µs, as the mean of three
runs. The ci build is the profile CI tests with. The release build is the
cabinets' profile with link-time optimization off and 16 codegen units.

| Machine | Build | Chess, bare floor | Chess, grass along it | Tanks, bare floor | Tanks, grass along it |
| --- | --- | --- | --- | --- | --- |
| Workstation | ci | 0.90 to 0.99 | 3.24 to 7.19 | 1.25 to 1.44 | 1.57 to 1.84 |
| Workstation | release | 0.88 to 0.90 | 3.17 to 6.87 | 0.94 to 0.98 | 1.19 to 1.43 |
| HyperPixel | ci | 2.64 to 2.73 | 8.05 to 18.04 | 3.74 to 3.97 | 4.48 to 5.42 |
| HyperPixel | release | 2.59 to 2.73 | 8.18 to 17.40 | 2.56 to 2.66 | 3.14 to 3.91 |
| Picade | ci | 7.12 to 7.33 | 21.53 to 48.49 | 9.27 to 9.92 | 12.12 to 14.69 |
| Picade | release | 6.60 to 6.86 | 20.24 to 46.45 | 6.77 to 7.24 | 8.92 to 11.22 |

In each cabinet's own view, the release build's look for the board's place
takes 2.7 µs on the HyperPixel's bare floor and 15.5 µs with grass along it,
and 6.6 and 24.3 µs on the Picade's. That is under half a percent of the
Picade's idle loop, and under 0.2% of the 16.7 ms between two refreshes.

#### Ten-minute visits on the cabinets (2026-11-29)

This trial and the next predate #894's move of the chess duck to the room's
pull, when a visit packed up 9 minutes 50 seconds in and had ten seconds to
set up and ten to go.

A trial build of the ten-minute visits ran on the same two cabinets, from
`/tmp` in the raster renderer, with the 12-hour format and the date shown and
the events off. The client was started with `--seed 809`. That run's first
match has the crow play White at 100,000 positions a move, the most a bird
can draw, and the duck at 50,119. The trial traced ten minutes of the idle
Clock, and then `clock trigger chess` asked for one visit. The Picade ran the
trial twice, the first time without the idle Clock. The run's records stay
on the workstation.

Every visit played the same game the same way. The birds began to play 8.0 s
after they came on the HyperPixel and 8.2 s after on the Picade. Their time
for play was up 9 minutes 50 seconds in, after 193 actions, and they were gone
7.6 to 7.7 s later. Each visit recorded `time-up` and was not cut short. It
stayed 35,857 ticks on the HyperPixel and 35,860 on the Picade, and its ticks
kept time with the wall clock, at 60.00 a second.

A test build timed the searches of the match's first 194 actions as the
Clock's thread takes them, 4,000 positions a quota, three times on each
cabinet and once on the workstation. It was built in the cabinets' profile
with link-time optimization off and 16 codegen units.

| Machine | The crow's search, 100,000 positions: median, longest | The duck's, 50,119 positions: median, longest | The longest quota |
| --- | --- | --- | --- |
| Workstation | 14.2, 19.3 ms | 6.9, 9.4 ms | 1.0 ms |
| HyperPixel | 38.4 to 38.5, 52.4 ms | 19.0, 25.8 ms | 2.8 ms |
| Picade | 94.2 to 94.5, 127.8 ms | 46.4 to 46.6, 61.8 ms | 7.9 ms |

The crow's search took at most 26 quotas and the duck's 13, so each bird's
move was ready within 26 or 13 frames of its turn of 180. Each quota runs on
a thread of its own and takes under half the 16.7 ms between two refreshes.
Making a search, which the Clock does in its own step once a turn, took at
most 0.4 ms on the HyperPixel and 2.1 ms on the Picade.

From the moment the birds came until they had gone, the trial traced the
loop 240 loops at a time, back to back, and it traced the idle Clock the same
way. The traces hold 96 to 97% of the loops. Every fifth time, between two
traces, the trial read the Clock's state, and it read nothing while a trace
ran. A visit's first three traces, its first 12 s, cover the birds coming,
setting up the board and making the first move. Its last two cover their
packing up and leaving, from 590 s in.

| Cabinet | Clock | Loop CPU: mean, 95th percentile, longest | Refreshes skipped |
| --- | --- | --- | --- |
| HyperPixel | Idle, ten minutes | 1.48, 1.72, 1.99 ms | 0 |
| HyperPixel | The visit's first 12 s | 1.91, 2.33, 2.74 ms | 0 |
| HyperPixel | Playing | 2.00, 2.30, 2.95 ms | 0 |
| HyperPixel | Packing up and leaving | 1.66, 1.92, 2.06 ms | 0 |
| Picade | Idle, ten minutes | 5.45, 7.04, 8.77 ms | 1 |
| Picade | First visit, its first 12 s | 6.71, 9.22, 10.32 ms | 0 |
| Picade | First visit, playing | 6.95, 9.12, 11.01 ms | 1 |
| Picade | First visit, packing up and leaving | 6.35, 8.12, 9.40 ms | 0 |
| Picade | Second visit, its first 12 s | 6.71, 9.21, 11.13 ms | 0 |
| Picade | Second visit, playing | 7.01, 9.23, 11.62 ms | 1 |
| Picade | Second visit, packing up and leaving | 6.24, 8.26, 9.54 ms | 0 |

The HyperPixel showed every refresh in turn, through the idle Clock's ten
minutes and the whole visit. Its counters account for every refresh between
two traces as well.

On the Picade each visit skipped one refresh, 143 s into the first and 309 s
into the second, and the idle Clock skipped one in its ten minutes.
All three came the same way. A loop that had spent 5 to 8 ms on the CPU
handed its frame over within 3.3 ms of a refresh, and the frame was shown not
at the next refresh but at the one after. The second visit's came while the
crow searched, and the first's 2.1 s after the crow's search had ended. So
the birds do not cause them: the Picade misses a refresh about once in ten
minutes, whatever the Clock shows. The gaps between its traces may hide one
or two more, in the idle Clock as in the visits.

A visit's loop takes 0.5 ms more than the idle Clock's at the mean on the
HyperPixel and 1.5 ms more on the Picade. Its longest, 11.6 ms on the Picade,
leaves 5 ms to spare. A visit costs no more as it goes on: in its tenth
minute the loop took 1.8 ms at the mean on the HyperPixel and 6.6 ms on the
Picade, against 2.1 and 7.2 to 7.3 ms in its first.

#### The birds' searches on the cabinets (2026-11-30)

A trial build of main at 70735bab ran on the same two cabinets, from `/tmp`
in the raster renderer. Its settings had auto-start off, the Clock chosen in
the launcher, the 12-hour format with the date shown and the events off. The
client was started with `--seed 809`, so the run's first match again has the
crow play White at 100,000 positions a move, the most a bird can draw, and the
duck at 50,119. On each cabinet the trial asked for one whole visit with
`clock trigger chess`. Then it asked for eight short ones, each sent home
during a search of the crow's, and a last one that it left for the launcher
during a search. The run's records stay on the workstation.

The whole visit played 193 actions, as the last trial's did. Its time for
play was up 9 minutes 50 seconds in, and it was gone with `time-up` after
35,860 ticks on the Picade and 35,857 on the HyperPixel, as before.

A test build timed the searches of the match's first 194 actions three times
on each cabinet and once on the workstation, 4,000 positions a quota, as the
Clock's thread takes them.

| Machine | The crow's search, 100,000 positions: median, longest | The duck's, 50,119 positions: median, longest | The longest quota | Making a search, at most |
| --- | --- | --- | --- | --- |
| Workstation | 14.3, 19.4 ms | 6.9, 9.4 ms | 1.0 ms | 0.03 ms |
| HyperPixel | 38.2 to 38.3, 52.4 ms | 18.8 to 19.0, 25.8 ms | 4.0 ms | 1.0 ms |
| Picade | 94.1 to 94.9, 129.5 ms | 46.3 to 46.5, 61.6 ms | 6.9 ms | 1.6 ms |

The crow's search took at most 26 quotas and the duck's 13. The crow's 58th
move needed none: it had one legal move, and a search that has finished when
it is made needs no thread.

No search goes past the shared caps. A bird's strength is drawn within 1,000
and 100,000 positions a move, and `SearchJob::new` holds every search's depth,
captures and table within `MAX_DEPTH`, `MAX_QUIESCENCE` and `MAX_TABLE_BITS`.
The birds' most, 100,000 positions, is a hundredth of `MAX_PLAY_NODES`, and
their table is Normal's 1 MiB, a sixty-fourth of the 64 MiB cap. While one of
24 searches ran, the test build's resident memory rose by 1.9 MiB at most, and
the allocator kept what a search gave back for the next. After the first
search the test build held 6.4 MiB, and from the tenth to the 24th 7.3 MiB,
the same to the KiB on both cabinets.

The test build also let searches go as `Play` does when the birds are sent
home. It took each of the match's first 100 actions twice, with two draws: it
set the search going, advanced it a frame of 16.7 ms at a time and dropped it
at a moment drawn at random. 97 of each 100 were still searching when they
were dropped. The table gives how long the drop took to return and how long
until the search's work, its table with it, had gone.

| Machine | The drop returned: median, longest | The work had gone: median, 95th percentile, longest |
| --- | --- | --- |
| Workstation, once | 1, 4 µs | 7, 19, 64 µs |
| HyperPixel | 3 to 4, 23 µs | 48 to 49, 73, 142 µs |
| Picade | 11 to 12, 444 µs | 128 to 141, 224 to 235, 1,105 µs |

In the client, the test build watched the client's threads every millisecond
and sent the birds home with `spacewars-cli input press`. It pressed Next and
a player's join in turn. Next is `west` on the Picade, its upper-right blue
button, and `right-shoulder` on the HyperPixel, and the join is `north` on
both. Each press came 0, 100, 200 or 300 ms into the crow's search. From the
moment the test build ran the press until the search's thread had ended took
80 to 116 ms on the Picade and 83 to 117 ms on the HyperPixel. The CLI's way
to the Clock is most of that. Asking the client anything took the CLI 46 ms
at the median on the Picade and 49 ms on the HyperPixel, and a press asks
twice, once for the screen it is pressed on and then to press. Each visit
recorded its ending, `next` or `player`, and no search began after it.
Leaving the Clock 150 ms into a search, by pausing and choosing Return to
launcher, ended the search's thread 183 ms after the pause was asked for, on
both cabinets.

The trial traced the whole visit as the last trial did, 240 loops at a time,
back to back. This time it used `render-trace start-work`, whose host clocks
time the Clock's step apart from the rest of the loop. They cost the loop 0.4
ms at the mean on the Picade and 0.05 ms on the HyperPixel, against a trace of
the idle Clock without them. The traces hold 95.7% of the visit's loops on the
Picade and 97.4% on the HyperPixel. Meanwhile the test build noted, every 2
ms, when each search's thread began and ended. It read the same clock as the
traces' flip times, so each loop is in a search or not: a loop is in one if
the search's thread was alive at any time in it. The test build saw 193
searches on each cabinet. The crow's took 25 or 26 frames, 416 ms at the
median, and the duck's 12 or 13, about 200 ms.

| Cabinet | Loops | Loop CPU: mean, 99th percentile, longest | The step's longest wait | Refreshes skipped |
| --- | --- | --- | --- | --- |
| HyperPixel | In the crow's search, 2,422 | 2.07, 2.58, 2.97 ms | 2.6 ms | 0 |
| HyperPixel | In the duck's search, 1,212 | 2.09, 2.59, 2.88 ms | 1.7 ms | 0 |
| HyperPixel | In no search, 32,366 | 2.03, 2.49, 2.89 ms | 0.5 ms | 0 |
| Picade | In the crow's search, 2,390 | 7.24, 10.15, 11.79 ms | 7.9 ms | 0 |
| Picade | In the duck's search, 1,220 | 7.26, 10.13, 10.76 ms | 5.7 ms | 0 |
| Picade | In no search, 31,190 | 7.25, 10.09, 11.64 ms | 0.9 ms | 0 |

A search costs the loop nothing on average, and no loop's CPU came within
4.9 ms of 16.7 ms. No refresh was skipped in a traced loop of the whole visit
or the short visits, on either cabinet. Between two traces, the HyperPixel's
counters account for every refresh as well, and so do both cabinets' in the
short visits. On the Picade, three of the whole visit's 144 gaps between
traces each held one skipped refresh, as one or two gaps did in each of the
last trial's visits there. The trial reads each trace in those gaps, and the
traces cannot show what happened in them.

A step's wait is its wall time less its CPU time. Outside a search no step
waited as long as a millisecond. In a search, 19 did: 14 in the Picade's
visit, for 2.3 to 7.9 ms, and 5 in the HyperPixel's, for 1.7 to 2.6 ms. Each
of those steps took one and a half times a tick's usual CPU time or more, as
two ticks do. A loop's host step runs a tick for each sixtieth of a second
that has built up since the last, so now and then a loop runs two ticks and
another none: 433 of the Picade's traced loops ran none, and 81 of the
HyperPixel's. Each tick in a search waited for the quota in hand and ordered
the next. So the second of two ticks in one loop waited for the whole quota
that the first had ordered a moment before. No quota was late otherwise.
None of these loops missed a refresh. The busiest, on the Picade, was busy
for 14.5 ms of its 16.7: 6.0 ms of CPU and the 7.9 ms wait. But a Picade loop
takes up to 11.8 ms of CPU while the birds play, so a second tick in a busy
loop during a long quota could have cost a refresh there. On the HyperPixel
the busiest left more than 11 ms to spare.

After each of the ten visits, the trial read the client's memory and threads,
and after the first nine the Clock's state; the tenth took the Clock with it.
Once each of the nine had gone, the arena held no claim, resident, body,
collider or joint, as before the first, and the scene had no bodies or
colliders. The arena had granted nine claims, released nine and refused none.
The client had 22 threads before the first visit and after each, none of them
a search. Its resident memory rose by 3.8 MiB over the whole visit on the
Picade and 3.3 MiB on the HyperPixel, then by 8 KiB over the eight short
visits on each. The first short visit played three actions before the birds
were sent home and lasted 25 s, and each of the others played two in 22 s.
The match went on from where the last visit left it, as it does after an
interruption.

#### Ticks that do not wait for the search (2026-11-30)

The trial above found one way for a search to hold up the loop: the second
of two ticks in one loop waited for the quota that the first had just
ordered. Now a tick before the bird must reach reads only the reports that
the search's thread has already given, and sets the next quota going without
waiting. When a loop runs two ticks, the thread takes their quotas one after
the other, and a later tick reads both reports. The tick at which the bird
must reach waits for every quota set going, so the bird reaches with what the
same quotas found as before.

A trial build of the change, made on main at 70735bab, ran the trial above
again on both cabinets, without the test build's runs at the launcher. The
Picade then had a second whole visit. Each whole visit played the same 193
actions and was gone with `time-up` after the same number of ticks as before,
and each short visit ended on the same action as before. Where samples of the
Clock's state from the two trials fell on the same action, as they did at 44
actions, the last move was the same.

| Cabinet | Loops | Loop CPU: mean, 99th percentile, longest | The step's longest wait | Refreshes skipped |
| --- | --- | --- | --- | --- |
| HyperPixel | In the crow's search, 2,420 | 2.04, 2.54, 2.89 ms | 0.07 ms | 0 |
| HyperPixel | In the duck's search, 1,213 | 2.07, 2.58, 2.75 ms | 0.07 ms | 0 |
| HyperPixel | In no search, 32,367 | 2.00, 2.48, 2.81 ms | 0.3 ms | 0 |
| Picade, first visit | In the crow's search, 2,396 | 7.17, 10.09, 11.07 ms | 4.6 ms | 0 |
| Picade, first visit | In the duck's search, 1,239 | 7.19, 10.24, 11.11 ms | 0.1 ms | 0 |
| Picade, first visit | In no search, 31,165 | 7.18, 10.09, 12.11 ms | 2.0 ms | 1 |
| Picade, second visit | In the crow's search, 2,406 | 7.07, 9.99, 11.63 ms | 0.6 ms | 0 |
| Picade, second visit | In the duck's search, 1,230 | 7.00, 9.88, 10.88 ms | 0.3 ms | 0 |
| Picade, second visit | In no search, 31,164 | 7.08, 9.85, 11.18 ms | 0.8 ms | 2 |

A loop ran no tick if its host step did not run or took under 0.02 ms of
CPU, and two if its step took at least 1.4 times a tick's usual CPU time
beside a loop that ran none. In a search, 5 of the HyperPixel's loops ran
two, and 14 and 20 of the Picade's in its two visits. None of their steps
waited as long as 0.04 ms. In the last trial, the steps of such loops in a
search waited up to 2.6 ms on the HyperPixel and 7.9 ms on the Picade.

In the Picade's first visit, five other steps waited over a millisecond, each
in a loop of one tick with no loop near it that ran none: four in the crow's
searches, for 1.2 to 4.6 ms, and one in no search, for 2.0 ms. In this build
a tick has nothing of the search's to wait for until the bird must reach.
Each of those steps took under 0.5 ms of CPU, so for the rest the client's
main thread was off its core, and the traces do not show why. None of these
loops missed a refresh. In the Picade's second visit, and on the HyperPixel,
no step waited as long as a millisecond.

No loop's CPU came within 4.5 ms of 16.7 ms. The HyperPixel skipped no
refresh. The Picade skipped one in its first visit and two in its second,
each in a traced loop outside any search, from 0.1 to 2.5 s after a search
had ended. Each of those loops took under 10 ms of CPU and its step waited
0.1 ms at most, but its flip came 33 ms after the one before. This time no
gap between traces held a skipped refresh, where in the last trial three did.

Sending the birds home took as long as before. From the moment the test build
ran the press until the search's thread had ended took 65 to 116 ms on the
Picade and 82 to 116 ms on the HyperPixel, and each visit recorded its ending,
`next` or `player`, with no search after it. Leaving the Clock 150 ms into a
search ended the search's thread 165 and 199 ms after the pause was asked for
on the Picade, and 183 ms on the HyperPixel. As before, once each visit that
kept the Clock had gone, the arena held no claim, resident, body, collider or
joint, it had released every claim it granted and refused none. After every
visit the client had 22 threads, none of them a search. Its resident memory
rose by 4.0 and 3.7 MiB over the Picade's whole visits and 3.0 MiB over the
HyperPixel's, then by 68 KiB over the eight short visits on the Picade and
72 KiB on the HyperPixel.

### Managed floor and drain

The ordinary floor is **closed by default**, including unsynchronized startup,
idle/cooldown, Color Cycle, Marquee and Digit Slide. Falling acquires the center
drain before creating its temporary material, standalone or in the arena
beside a stranded spaceling, whose floor the drain opens in. It stays fully
open through
recovery/cleanup, then closes after the event's bodies and remaining visuals
have been released. Preview replacement, resize and
restart use the same ownership boundary. Pausing or disabling a currently running
event does not close the drain underneath it. During a duck visit, Falling
instead borrows the duck's existing course/panels without opening a second drain.

Rain and normal Meltdown own a shared load-responsive floor: two panels start flat and closed,
gently slope/retract as water accumulates, then close more slowly as it drains.
Measured nearby runoff delays closure, and Rain's duck in the passage holds enough
clearance to get out. Thin residual drips cannot latch the hatch at its peak
opening. The same panel geometry drives the water bed, visible banks and two
persistent kinematic colliders while Rain's duck exists. Meltdown instead tests
its ballistic blocks against the panel tops without creating any rigid bodies.
Both events also give falling water the panels' finite solid shapes: an outfall
hitting the opposite drain wall loses inward motion and slides along it. Shared
water rendering clips the stream's width at those walls. This prevents drain
penetration; it does not yet add the outward splash effect proposed in #102.
No attraction force pulls water or the duck to the drain. During event recovery,
remaining water is explicitly reclaimed and the responsive floor blends back
to the ordinary closed floor; that visual recovery is not physical drainage.

The obstacle-course Duck and development water labs own their custom floors
instead; they do not also open the ordinary drain. Their physical floor/pit/tank
geometry is unchanged. The Duck course keeps its entrance/exit fade to the
ordinary closed floor; water labs return to it on completion.

One small scenario-owned manager tracks the timed event's and the visit's
independent floor claims; the floor closes only after both have released it.
Its fixed geometry supplies Falling's slabs. Rain and Meltdown's shared
event-owned actuator updates only each event's two existing
floor pools, conservatively remapping retained water and releasing uncovered
strips. It reuses allocated scratch and, in Rain, persistent colliders. The event manager
itself still needs no per-tick request queue; other events keep their old floors.

`clock state` reports `floor`: `closed`, `drain-open`, or `event-owned` in both
JSON and text diagnostics. Schema 15 requires a matching client and CLI; this
does not add another saved setting or change the Clock action payload version.

Focused regressions cover each event's complete ownership lifetime, pause,
replacement, resize/restart, and matching floor/pool bounds at six aspect ratios:

```sh
cargo test --locked -p scenario-clock floor_tests
cargo test --locked -p engine-client --bin engine-client managed_floor
```

The real-client Rain workflow also checks the floor state through preview,
paused controls, cleanup and restart. Rendering tests retain exact clock-face
recovery while allowing the intended drain closure below it.

### Snow on the digits and evergreen

In Clock, open **Settings → Events → Snow**. Play works even when automatic
snow is off. A storm can start on a bare floor or during a duck visit.
Choose [Evergreen](#growing-an-evergreen) to grow a grove and see its first
storm. Snow alone leaves an empty bank empty. To start with the established
tree from Garden Lab, launch the client with the tree fixture and open Clock.

```sh
SPACEWARS_CLOCK_ARENA_FIXTURE=evergreen cargo run --locked --profile ci -p engine-client
# In a second terminal with the matching CLI
spacewars-cli clock trigger snow
spacewars-cli clock wait --event snow --phase settling --timeout 35s
spacewars-cli clock state --json
```

![Snow gathering on the live digits and evergreen](screenshots/clock/snow-picade-snowing.png)

Follow the same scene through [settling](screenshots/clock/snow-picade-settled.png),
[melting](screenshots/clock/snow-picade-melting.png),
[drainage](screenshots/clock/snow-picade-draining.png) and
[the end of the storm](screenshots/clock/snow-picade-clear.png).
The pictures come from the client render test at 1024 × 768. It also exercises
[800 × 480](screenshots/clock/snow-hyperpixel-settled.png),
[portrait](screenshots/clock/snow-portrait-settled.png) and 1280 × 720.

**Timing.** Snow is periodic event 17. It holds one slot through cleanup.
The usual cooldown applies and another automatic storm must wait 45 seconds.
Pausing stops the storm. The reading stays live and a font change waits for
the event to end. Two storm schedules exist depending on the `snow_amount`
setting (`Flurry`, `Varied`, or `Deep`):

| Flurry (s) | Deep (s) | Phase | What happens |
| --- | --- | --- | --- |
| 0–15 | 0–26 | `snowing` | A seeded shower falls from the canopy (Deep packs landed clumps into granular drifts). |
| 15–18 | 26–48 | `settling` | Emission stops; in Deep storms, Duck carves snowballs from the drift to stack a solid pixel snowman and Crow crowns it. |
| 18–28 | 48–60 | `melting` | Clumps, snowpack columns, and snowman rows thaw into real meltwater. |
| 28–38 | 60–72 | `draining` | The water load opens the panels. A course keeps its gaps. |
| 38–40 | 72–74 | `clearing` | Residual pools recede and the event releases its claim. |

**Weight and support.** A clump measures 1.6 × 0.8 m. At one meter deep and
0.125 tonnes per cubic meter it weighs 160 kg. It becomes 0.16 m² of water.
Both storm modes allow up to 256 live snow clumps at once; a Flurry schedules 256
emission opportunities while a Deep storm scales from 900 to 1,650 emission
opportunities with room span and digit height as settled clumps pack into the
granular snowpack. Each emission opportunity tries up to six positions.
In a Flurry the aim is at most half a cell pitch on a digit and one and a half
pitches on the floor. Wind, collisions and a passing duck can move snow into
deeper piles. A rejected slot adds no mass and leaves no backlog.

The lit cells, colon and meridiem catch clumps. When a cell goes dark,
anything it held can fall onto the next ledge. The arena steps once for snow,
duck, crow and tree together. A player can take over a visit or leave and
rejoin while the terrain stays in place. On an otherwise empty floor the
panels have an 8 m maximum drop and a 1.8 m maximum half-gap in a Flurry or a
2.6 m maximum half-gap in a Deep storm. A visit that
already owns the floor keeps its geometry. New panels favor the other entrance
if a root ball blocks the chosen one and the other side is clear.

The root balls and wood take the load directly. Up to 64 massless needle
fans per tree attach to branches for the storm. Their shapes follow growth,
motion and breakage. The solver applies the clump's weight once through
those contacts. The same foliage supplies shade throughout the visit, and
snow adds its own shadow. Dead wood can hold snow. A storm can leave the
tree leaning, damaged or toppled. Ending it never repairs the tree or
replenishes its stores.

**Returning to level.** The panels tilt to drain the pool. The tree rides
the soil as it moves. Over the last two seconds the remaining water load
falls with the square of the time left. The panels respond to that change
before the event releases the floor, so the last step back to level is small.

**Reading the result.** `clock state --json` keeps `snow` through cooldown
and until the next storm or restart. `on_tree` counts clumps on all the
trees, including supported stacks.
`tree_load_kg` is their mass, while `shed` counts distinct clumps that
dropped at least one clump height clear of the tree. The contact scan has
a budget of 10,240 per tick. The water system has 384 parcel slots.
A full queue leaves a clump solid for another attempt. `interrupted`
distinguishes a replacement or resize from a full storm (2,400 ticks for a
Flurry or 4,440 ticks for a Deep storm).

The area fields count square millimeters of meltwater, including the water
still in snow. The first sum closes exactly. The second allows 2 mm² for
rounding each water quantity independently.

```text
admitted = frozen + exited + melted + reclaimed_snow
melted   = pooled + in_flight + drained + reclaimed_water
```

**Reproduction.** Set `SPACEWARS_CLOCK_ARTIFACTS` to a directory outside
the checkout to save both PNG and SVG frames from the render test.

```sh
cargo test --locked --profile ci -p scenario-clock --lib events::snow
cargo test --locked --profile ci -p engine-client --bin engine-client -- both_adapters_draw_snow
cargo test --locked --profile ci -p scenario-clock --lib profile_snow -- --ignored --nocapture --test-threads=1
```

**Workstation measurement.** On the Ryzen 7 9800X3D workstation running
Linux x86-64 and Rust 1.89.0, `profile_snow` used the CI profile, seed 9,
the 4:3 face at 12:34 and all 2,400 ticks. Times are microseconds for the
median, 95th percentile and maximum tick. Frame construction ends at
`render_frame` and excludes rasterization and display. Other build and test
work was running on the workstation.

| Scene | Update (µs) | Frame construction (µs) | Peak bodies of snow | Peak contact checks | Peak water parcels |
| --- | --- | --- | --- | --- | --- |
| Bare floor | 132 / 446 / 8,612 | 96 / 133 / 3,796 | 245 | 1,858 | 275 |
| Evergreen | 327 / 674 / 5,361 | 116 / 152 / 3,101 | 243 | 1,836 | 277 |

In the second run the tree held up to 1,920 kg. Of 40.96 m² admitted,
3.68 m² left as snow and 37.28 m² melted. The drain carried off 21.94 m²
and cleanup recovered 15.34 m². A full cycle on Picade still needs timing.

### Rain and the rubber duck

Choose **Rain: Off / Varied / Light / Medium / Heavy** in the launcher settings
or the pause menu's **Settings**. Varied chooses a seeded amount for each visit;
changing the setting affects the next event, not water already falling. Rain's
amount is separate from the global Calm/Demo event frequency. Older settings
default to Varied with Rain enabled, preserving all existing choices.
Press Rain's **Play** in **Pause → Settings → Events** to run it immediately,
including when Off.

Rain ramps up and down over 20 simulated seconds. Stratified, jittered drops
collect on lit digit pixels, spill through their real gaps and reach the two
sloping floor pools. A wet time change releases water from retired pixels.
Local water must
remain at least 0.65 digit-pitches deep for half a second before the hatch opens;
depth is checked again before releasing one duck. Light showers normally never
reach that threshold, so no duck appears. The entrance door closes and disappears after
release. With an existing automatic/player visit, Rain instead shares its
course and suppresses this extra passive actor (see automatic visits below).

Rain falls at the world's 18 m/s², as Meltdown's and the Aquarium's water does.
The 20 seconds of rain and the 2 seconds of cleanup are the event's own; only
the drain is paced by the water's fall. It took 20 seconds at the room's old
pull and is 2.17 times as long at the world's, sqrt(85 / 18) on the cabinet:
43.4 seconds, and 38.8 on the HyperPixel and 64.7 in portrait at their own
pace. On the cabinet a drop leaves the canopy at 101.4 units a second with a
0.13-second streak, 220 and 0.06 at the old pull, and as much quicker or
slower as the display's pace elsewhere. The floor's panels open no
faster than the water can follow them, so at the world's pull they open more
slowly. On the cabinet a heavy shower opens the floor fully at 14.5 seconds and
releases the duck at 9.4 to 10.2 seconds; 90% has drained 25.5 seconds into
the drain and 94.8% by its end. A light shower has drained 58.6% by the drain's
end, and the cleanup reclaims the rest.

The rubber duck is a passive dynamic Rapier box with density 0.45 relative to
water. Existing `BuoyantBody` integration applies buoyancy, flow-relative drag
and torque to its actual pose. There is no swimming AI, surface snapping or
drain attraction. The hull clears either drain lip in every orientation; once
unsupported it falls under gravity. Its sprite follows the body's rotation.
This is one-way coupling: the duck does not displace water yet, and falling
parcels do not directly push it. Future player/bot forces can be applied at the
same physical-body boundary without replacing the flotation model.

With Classic, the event uses **320 columns, at most 1100 water parcels, and one dynamic body**:
128 floor columns plus 192 digit columns; 192 parcel slots are protected for
atomic digit retirement. A drop falls 2.17 times as long at the world's pull as
at the room's old one, 3.24 times on a portrait display, so more are in flight:
at most 771 at once, on a portrait display, where there were at most 283. With
its release slots, Matrix on a portrait display needs 997 of the 1100; at the old
pull Classic needed at most 477 of 512. With a duck there are four bodies/five colliders: one
duck, two persistent moving panels and a fixed pair of side walls. The rigid
world is the run's arena, which the visit claims and lets go when it exits; the
world goes with it unless residents keep the arena.
Source admission
reserves two new parcel slots for this tick's outlets; already airborne outlet
parcels count toward the same budget. Capacity pressure defers unadmitted rain
without inventing or deleting liquid. Remaining requested rain is cancelled when
the source ends. The digits, colon and AM/PM remain anchored and live throughout.

The last two seconds explicitly reclaim remaining water, fade any stranded
duck and blend any remaining panel opening back to the ordinary closed floor.
This is bounded cleanup, **not** a successful drain exit. `clock state`
reports the resolved amount, seed, local/required depth, water accounting,
capacity counters and duck pose. Its duck phase distinguishes `waiting`,
`opening`, `floating`, `exited`, `not-spawned`, and `reclaimed`.
Volumes use full-size digit-cell area equivalents (1,000,000 micro-units per
cell); injected ≈ pooled + in-flight + drained + reclaimed, allowing independent
rounding. Rain also reports `floor_open_milli` (0–1000), `floor_load_milli`
(average depth in world units × 1000), `floor_motion_deferrals` and
`floor_clearance_holds`. These fields default to zero when reading older state.
The top-level floor mode is `event-owned` throughout Rain, even at its closed
start; ownership is distinct from opening. Requested/scheduled budget is not additional liquid. Rain diagnostics
are null once the event is over. Pause freezes everything; resize, restart and
preview replacement release all temporary resources.

Tests cover still-water equilibrium, the same drain run with drag on/off,
seeded replay, depth-gated entry, source backpressure, conservation, deadline
cleanup, live time and settings, both render paths, and real-client controls.
The initial sweep of three display shapes × eight seeds produced 48 physical
drain exits in Medium/Heavy and 24 no-spawn Light runs. This is a regression
sample, not a guarantee for every possible seed. See the
[performance lab](clock-performance-lab.md) for the fixed Heavy Rain benchmark.

Local validation for this slice: 474 selected unit tests and four headless
binary tests passed; all ten Clock real-client workflows were verified on the
local X display. Raster/menu captures were checked at device-sized viewports;
no Pi deployment was performed. Rust 1.89 workspace/all-target checking, formatting,
and strict scoped Clock/common/control/CLI lint passed. Full-client strict lint
still reports existing warnings in unrelated host/raster/gamepad/mission code;
those were left outside this change.

#### Lightning (#625)

A Medium or Heavy shower brings lightning: a jagged bolt from the canopy to the
highest thing below it, and a flash that lights the room. A Heavy shower
strikes three to five times and a Medium one once or twice; a Light shower
never does, and Varied strikes as the amount it chose. The storm plans its
strikes as the shower begins, from a seeded stream of its own, most where the
rain falls hardest, between 12% and 92% of the 20 seconds it rains, and at
least 2.5 seconds apart.

A strike is one to three strokes down the same channel, 4 to 7 ticks apart; one
strike in five has a single stroke. Each stroke flashes the room, the first at
full light and the others at 60% to full, and each flash falls to a fifth over
the next five ticks. The flash is gone within a quarter second of the last
stroke and the bolt, which fades a little slower, within a third. The room
never flashes more than three times in any second, the most WCAG 2.3.1 allows,
so as not to set off seizures in people with photosensitive epilepsy. DirtSim's
storm, which flashes two to five times 30 to 80 ms apart, goes past that.

The bolt leaves the canopy up to a cell and a half to either side of where it
strikes and comes down in steps of about half a cell, wandering, kinking now
and then, and drawn toward what it strikes: the top of a lit cell, the water
pooled on the floor once it is a twentieth of a cell deep, or the floor. A
long bolt throws one to three forks, mostly away from where it goes on, which
die out above the floor and above what it struck; a short bolt has fewer or
none. A bolt comes down beside the duck, never on it. Where it strikes, seven
to twelve sparks fly up and out, white-hot and cooling to orange, and fall
back at the room's pull, gone within 1.3 seconds.

The bolt draws over the face and its water and under the creatures, the frame
and the lamps: a white core in a blue glow, a wider, fainter haze around them,
and soft light where it leaves the canopy and where it strikes. The flash
lights, in place, the opaque things the room is made of, each layer by its own
gain: at full flash the wall, the unlit cells and the creatures go 30% of the
way to a pale blue-white, and the floor, the canopy, the duck, the frame and
the doors 26%. Lit cells, glows, shadows, water, text and the lamps keep the
light they have. Both render paths draw the same frames.

Lightning only reads the water. It adds and takes away none and pushes
nothing, so the shower, its water and its duck are exactly what they would be
without it. Nothing is damaged. Lively lamps see the bolt on the tick it
strikes: every strike dips their power and a near one takes a lamp out, as
[What the lamps do](#what-the-lamps-do-631) describes. Steady lamps rest
through it.

**Cost.** On the development workstation, in the `ci` profile, a Heavy shower
at seed 7 stepped beside the same shower without lightning took the same
72 µs a step. While a strike showed, building its frame took about 3 µs more,
78 µs against 75, and rasterizing it 2.3% more: 2.00 ms against 1.95 at
800×480 and 4.03 against 3.93 at 1024×768. No cabinet has run it yet.

**Diagnostics.** The `rain` block of `clock state --json` carries
`strikes_planned`; `strikes`, those struck so far; `flash_milli`, the flash's
light now, 0 to 1000; and `last_strike`, the latest strike's `tick`, its
`strokes`, where its bolt left the canopy and struck as `top_milli` and
`ground_milli` (thousandths of a view unit), and its `target` (`digit`,
`water` or `floor`), or `null` before the first. They read as zero and `null`
from older state. `spacewars-cli clock state` prints a `Lightning:` line under
Rain when the shower plans strikes, and the `Lamps perceive:` line ends with
the bolt on the tick it strikes. That makes the state's schema 28.

**Isolation.** `ClockConfig::lightning`, on in every ordinary Clock, keeps
lightning out of fixtures that look at Rain's water. `SPACEWARS_CLOCK_LIGHTNING=0`
turns it off in the client.

The tests in `rain::lightning` cover how many strikes each amount plans over
300 seeds; strikes falling while it rains, most where it rains hardest and
never closer than 2.5 seconds; the room flashing at most three times in any
second, counting a rise and fall of a tenth of full light as a flash as WCAG
does, each stroke a flash of its own; a strike's light, full on its first tick
and gone a quarter second after its last stroke; a bolt dropping at every step
from the canopy to the highest surface below it and its forks dying out above
that, at three display shapes; a bolt keeping clear of the duck; and the
shower, its water and its duck unchanged by lightning. The tests in
`render::lightning` cover every shape of every bolt being a simple polygon, so
that both renderers fill it alike, at four display shapes over 16 seeds; the
bolt drawing only while its strike lasts; and the flash lighting only the
room's opaque things, each layer by its gain. A client test renders a strike at
800×480, 1024×768 and 480×800 through both paths: the frames match the shower
without lightning until the strike, which opens at full flash, brightens the
frame and shows the bolt, and match again 47 ticks later.

### Aquarium (#177)

Aquarium fills the Clock while leaving the current time readable. Six neon
tetras share a loose school, four striped zebra danios make faster runs, and
two corydoras pause over submerged floor and digit ledges. Fish enter and leave
through the visible water-filled passage in the left rail.

Aquarium is event ID **9**, available in the catalog, launcher enablement, the pause
menu's Settings, manual cycling and its **Play**. Older settings enable
it by default and retain previous choices. An explicit preview works when its
automatic switch or the event profile is Off. Automatic reuse has a 45-second
per-event cooldown within the existing global scheduler.

The 80-second sequence on the cabinet comprises **6 seconds filling, 40
swimming, 5 departure, 26 draining, and 3 residual recovery**. Only the drain is
paced by the water's fall: it took 12 seconds at the room's old pull and is 2.17
times as long at the world's 18 m/s², sqrt(85 / 18) on the cabinet, and 23.3
seconds on the HyperPixel and 38.8 in portrait at their own pace. The inlet
finishes after 5.5 seconds; fish admission is staggered. Fish gather near the
passage during the last eight seconds of swimming and count as exited only
after their complete silhouette crosses offscreen. Deadline removals count as
`failed_exits`, never as successful departures.

The target water level is 85% of the floor-to-canopy height, raised if needed
for a clear route above the digits and capped below the canopy. The floor
stays closed through departure. Retained water volume then determines its
target tilt: **15° at full load, 1° for a thin layer (0.05 glyph pitches), and
0° when dry**, with interpolation between those levels. Airborne water no
longer loads the floor. The maximum gap is 18% of the screen width. Speed and
downward acceleration are bounded, and closing yields to an occupied duck hull.

The floor can begin closing as water leaves; its peak angle need not reach the
full-load target. In the 80-second, 800×480, seed-177 fixture, 96.1% of the water
has physically drained after the 26-second drain (at 77 seconds). By the
penultimate tick, 96.39% has drained, 3.60% has been reclaimed, and 0.02% remains.
The final three seconds explicitly recover residual water, rather than treating
all cleanup as drainage.

#### Fish, digits and swimmers

There are at most 12 steering actors, with no native fish bodies. A bounded
96×64 navigation grid routes around lit cells, colon, AM/PM and retained course
geometry. Fish sample the current and share their [schooling behavior](fish-swimming.md#how-fish-respond-to-swimmers)
with Spacewars. A duck or a stranded spaceling can startle them. If the
swimmer stays still, a fish may come closer. The spaceling can watch the
school while it treads water. Solid digits block the view in both directions.
Their bodies retain a bounded pitch while facing changes through a narrowed
turn silhouette; clear-path lookahead smooths routes between glyphs. See the
[swimming review](fish-swimming.md) for behavior and the interactive comparison.
Time/format edits revalidate routes. A fish embedded or trapped by newly lit
geometry moves to the nearest reachable clearance point without changing its
identity; `clearance_corrections` counts these exceptional adjustments. Font
changes defer until the event ends.

Joining claims the run's arena beside the event, stepped once after the water.
An existing visit retains its controller, session, position and course/panels;
two visible lower liner bodies retain water beneath course gaps. New player
visits use the Aquarium panels. Dismissal removes the character, and the
visit's claim stays with its terrain for rejoining. Completion, replacement and
cancellation remove only event-owned resources, preserving a continuing duck.
The draining water can carry a duck that its player leaves alone down the
drain, which ends its visit.
The crow's existing water sensors cause it to leave a wet perch.

One event-owned fixed body provides cuboid colliders for every visible lit cell,
including the dim/bright colon and visible AM/PM. The duck collides with sides,
tops and undersides. Reading/format changes replace only this bounded cell list.
If a newly lit cell overlaps the duck, a nearest-clear-side correction preserves
its body/session and increments `duck_clearance_corrections`. Normal swimming
uses native contacts. The digit body is removed when Aquarium lets its claim go.

**Hold Down to dive**, with up to four seconds of downward strokes. Releasing
Down restores ordinary buoyancy. Two seconds resting at the surface refills an
empty allowance; releasing underwater does not recharge it. A small blue meter
shows remaining strokes and turns orange while an exhausted allowance recharges.
**Jump** swims upward and takes precedence over diving. A solid underside can
block ascent: paddle clear or swim around it. The shared controls also work in
other water events; this allowance does not introduce drowning or damage.

#### Water model and shared changes

Two retained pools have 64 columns each, with at most 278 airborne parcels. A
parcel is in flight 2.17 times as long at the world's pull as at the room's old
one, so the ceiling is 2.17 times the old 128. At most 225 were in flight at
once, at 16:9, with 211 on the cabinet, 221 on the HyperPixel and 197 in
portrait.
This remains a height-column approximation: interior glyphs and courses obstruct
actors without creating pressure cavities or displacing water. Fish do not
displace water. No glyph consumes the pools' eight-displacer budget. Seaweed and
predation remain deferred.

Aquarium uses the continuously actuated bed API, which carries bed velocity
between consecutive steps and bounds downward acceleration. Conservative
remapping and atomic capacity deferral preserve the water ledger. Rain and
Meltdown retain their existing quasi-static actuation path.

Newborn opposing outfalls mix before their birth movement can collect them in
the opposite pool. This prevents the narrow-gap recirculation that previously
raised a full tank above its original level. Attached outfalls keep a continuous
upper surface, correct their area on the underside, and split concave pieces
into convex triangles without highlighting internal seams.

Aquarium enables `WaterConfig::retain_spill_shapes`. Water uncovered by a
retracting floor retains its wet trapezoid/triangle. Deep opposing outfalls
retain their incoming material pieces, with vertical wet faces and swept convex
contact, when mixing cancels horizontal motion. Fixed history holds up to twelve
pieces and scales area during residual recovery. Geometry beyond that budget
uses the existing fallback. Rain and Meltdown keep the default shallow-stream
representation.

These pieces follow gravity; they do not exert pressure on each other.
Collection sweeps parcel centers. Thin strips can separate below the hatch or
briefly extend above a falling surface. All transfers preserve the ledger:
injected ≈ pooled + in-flight + drained + reclaimed, allowing independent
rounding of diagnostic micro-units.

`RetainedDrainFixture` isolates full (355-unit), half-full (177.5-unit), and
shallow (10-unit) loads using the actual actuator, without fish or cleanup.
At the world's pull sixteen seconds at 60 Hz drain 92.35%, 86.10%, and 37.47%,
where eight seconds drained 91.49%, 84.63%, and 35.13% at the room's old one;
30 Hz controls are within 0.06 percentage points. Both avoid capacity stalls. At
120 Hz, the production 278-slot budget limits drainage to 88.45%, 85.54%, and
36.71%; the floor defers conservatively. A 556-slot diagnostic control at 120 Hz
avoids stalls and drains 92.35%, 86.10%, and 37.47%. Production remains 60
Hz/278 slots.

#### Diagnostics and reproduction

`spacewars-cli clock state --json` reports Aquarium seed, species counts,
exits/failures, scatter/regroup, geometry corrections, navigation searches,
shared-world ownership, water/native steps, current and peak post-step parcel
counts, floor opening/tilt, capacity pressure and the water ledger. The peak
parcel count is recorded before residual cleanup. Aquarium state becomes null
on completion; a continuing player remains independently observable.

```sh
RUST_MIN_STACK=16777216 cargo test --locked --profile ci \
  -p engine-water -p scenario-clock -p engine-common \
  -p spacewars-control -p spacewars-cli

SPACEWARS_AQUARIUM_ARTIFACTS=/tmp/clock-aquarium \
  RUST_MIN_STACK=16777216 cargo test --locked --profile ci \
  -p engine-client --bin engine-client aquarium_visual_tests

SPACEWARS_KEEP_FUNCTIONAL_ARTIFACTS=1 cargo test --locked --profile ci \
  -p engine-client --test ui_control_functional aquarium_preview \
  -- --ignored --nocapture

SPACEWARS_DRAIN_GEOMETRY=/tmp/aquarium-geometry RUST_MIN_STACK=16777216 \
  cargo test --locked --profile ci -p scenario-clock \
  retained_drain_geometry_diagnostic -- --ignored
```

The UI workflow requires a display and tests saved enablement, preview while
disabled, swimming counts, pause and restart. It waits for the asynchronous
settings write before checking persistence. Core tests cover all four fonts,
three layouts (800×480, 1024×768, 480×800), both time formats, seeded replay,
changing digits, real/failed exits, crow departure, duck contacts and dive
recovery, scatter/regroup, existing courses, rejoin and cleanup. Renderer tests
cover 66 full-event, 24 isolated-load and 30 duck-input moments in both adapters.

For CPU-only full-cycle benchmarks:

```sh
./benchmark-clock.sh --client target/ci/engine-client \
  --cases aquarium,rain,meltdown --seconds 83 --repeats 3 \
  --scales 1 --renderer raster
```

These timings exclude display upload, drawing and vsync. The live command
`spacewars-cli host clock-benchmark aquarium` starts a repeating fixed-reading
fixture without saving settings, but disables injected controller input. Use a
normal Clock and `spacewars-cli clock trigger aquarium` for playable duck review;
a normal Restart exits the benchmark fixture.

[Picade qualification](clock-aquarium-validation.md) records source/binary
identities, full-cycle resource counts, CPU timings, actual page-flip intervals
and device screenshots, including the software raster and screenshot limits.

### Digit Slide

Digit Slide is triggered by a forward minute change, not the periodic lottery.
Only changed slots move: old cells roll out below while new cells enter from
above. Dim slot outlines stay fixed; the colon and AM/PM always follow the latest
reading. A minute/hour/midnight rollover works in either time format, including
12-hour blank leading digits. The transition is sampled from two four-digit
snapshots and elapsed ticks; it creates no bodies, particles or growing lists.
It uses fewer than 300 draw primitives, with clipping shared by both render paths.

Initial synchronization, backwards/skipped minutes, a forward reading gap over
three seconds, and zero-duration control synchronization snap to the latest time.
If another event or cooldown is active, the slide is skipped, never queued. A
changed target during a slide cancels it immediately; seconds/duplicate readings
do not restart it. Pause freezes playback. Format changes that alter the digits,
resize, restart and preview replacement release the transition. Turning its
switch Off leaves the current slide alone; the Off profile disables all automatic
events, including slides. With only Digit Slide enabled there is no periodic timer.

Manual `digit-slide` triggers and its **Play** roll the *current* digits
out and back in. They never fabricate a different clock reading. This preview
works even with the switch/profile Off and is reported as `preview: true`.

### Slot Machine

Each of the four digits becomes a number wheel in the current Clock font.
Starting from the digit on the face, each wheel counts up through 0 to 9 twice,
wrapping from 9 to 0. One blank row separates neighboring digits on the strip.
The window stays nine rows tall, so the top of the next digit stays distinct
from the bottom of the last one. Font changes wait until the spin finishes.

Slot Machine is a periodic event. Digit Slide still handles minute changes when
the face is free. The spin takes 300 ticks (5 seconds).

| Phase | Ticks | What happens |
| --- | --- | --- |
| `spin-up` | 60 | Every wheel accelerates from rest. |
| `spinning` | 120 | Each wheel holds its own speed, from about 7.4 digits per second on the left to 5.3 on the right. |
| `settling` | 90 | The wheels brake from left to right, starting 22 ticks apart. Each eases to a stop over 24 ticks. |
| `payout` | 30 | A light chases across the settled time. |

Every wheel covers 20 stops. The later a wheel locks, the more slowly it turns.
The event calculates position from the tick, so pausing and replaying preserve
the motion. The renderer clips moving cells to the same band as Digit Slide.
The dim anchors stay fixed, and the colon and AM/PM follow the live reading.

If the minute changes, each wheel still turning takes the new landing digit
without restarting or changing the numbers already passing through the window.
The `retargets` counter records the change. A wheel that has locked keeps its
digit until the ordinary face takes over. In 12-hour mode a blank leading slot
turns from the zero position and can land on a blank again.

A manual preview spins the live reading even with the switch or profile Off
and reports `preview: true`. A scheduled spin reports `false`.

The event creates no physics bodies. In the 10:42 rendering test across all
four fonts and three screen shapes, the busiest frame used 1,041 draw primitives
with Sans at 800×480. The test's 1,100 limit applies to that reading. The amount
of ink and the AM/PM label also affect the count. For example, at 1:24 AM in
Sans on the same screen, the busiest frame used 1,227 primitives.

`render::slot_machine_contract` checks the draw count, travel, anchors and
brightness. `events::slot_machine::tests` checks the digit sequence, timing,
lock order and changes to the reading.

Falling releases the illuminated digit pieces as compound rigid
bodies: their square cells stay together while the bars tumble and collide
with the arena floor, side walls, and each other. The floor's center drain opens
for the event and closes after reforming. Dim anchor cells remain visible behind the action.
In 12-hour mode, AM/PM tumbles with the digits: each letter is one small
compound body whose pixel colliders match its visible shape. There is no
second anchored copy of the label.

Color Cycle eases the illuminated cells and colon through violet, pink, gold,
and green, returning to the theme's colors. Digits remain anchored and
follow live time throughout; the event creates no physics objects.

Meltdown releases the lit digit cells roughly bottom-up, with small seeded
delays. They keep the face's colors and stay square and solid-looking while falling, including through
existing water. In standalone Meltdown, gravity, slight rotation and side-wall reflection remain cheap
ballistic motion, without rigid bodies or block-block collisions. Reaching the
actual inclined panel top converts each block once: normally 70% of its
area goes directly into the pool/drain across its footprint, while 30% sprays
upward as three small water drops. The drops use the same volume ledger and
parcel budget as spills; they rejoin a pool on descent or leave through the drain.
When parcel capacity is tight, optional spray is reduced and that volume goes
directly into the pool/drain instead. This replaces the earlier in-air softening
effect, following dirtsim's solid-block → floor impact → water sequence. Contact
uses the rotated square, not its bounding box; blocks that fit through the open
gap stay solid and count as drained material only after leaving the screen.
Water accumulates on the initially closed panels and makes them slope/open,
using Rain's load filtering and slow movement limits. The colon and dim
face outline stay visible. After 15.2 seconds on the cabinet, the latest time
rebuilds bottom-up over 3.25 seconds while remaining water is explicitly
reclaimed with eased timing.
The reusable `engine-water` model drives flow from surface-level differences,
with damping and conservative donor limits. There is no forced inward current.
The event lasts 18.45 seconds on the cabinet. Its blocks and water fall at the
world's 18 m/s², and its times are those it had at the room's old pull, 8.5
seconds in all, slowed by 2.17, sqrt(85 / 18) on the cabinet, and by each
display's own factor elsewhere, so that each keeps its shape: the blocks'
release waits, drift and spin, the melt, the drain and the refill. It lasts
16.5 seconds on the HyperPixel and 27.5 in portrait. Not all material drains
physically before its explicit final cleanup.

In 12-hour mode, AM/PM also breaks into its individual pixels. These retain
their smaller size and label color until floor impact; each supplies 0.0324 of
a full digit cell's water volume. Both effects latch the original letters while
material is falling, then recover to the **latest** AM/PM. Format changes during
an event take effect at recovery too: 12→24 fades/removes the old label, while
24→12 introduces the new label as the face reforms. The water-lab previews keep
their live, anchored face and fixed source volume.

The standalone Meltdown ceiling is **239 cells** (216 digit-grid cells plus at most 23
AM/PM pixels; Classic uses at most 119), **128 columns and 417 spill parcels**, with no Rapier bodies.
The slots beyond the labs' 278 accommodate water released by retracting floor
edges as well as ordinary overflow. Water leaves an edge a parcel a tick, and a
parcel falls 2.17 times as long at the world's pull as at the room's old one,
so the ceiling is 2.17 times the old 192. At 8:08 the most in flight at once
was 235 on the cabinet, 209 on the HyperPixel, 202 at 16:9 and 364 in portrait,
where a parcel falls 3.24 times as long. Optional impact spray is reduced once
69 parcels are live, 2.17 times the old 32; its volume goes to the bank/gap
rather than being deleted.
Stationary development water labs have 278 parcels, 2.17 times their old 128,
for the same reason, and their water falls at the world's pull as Meltdown's
does; on the cabinet the displacement lab's piston waits 2.17 seconds and
lowers, holds and rises over 3.25 seconds each, where it took 1 and 1.5 at the
old pull, and as much longer or shorter as the display's pace elsewhere.
Each 60 Hz tick uses four bounded pool substeps. Overflow travels as ballistic
parcels: the renderer stretches/thins their ribbons with falling speed, and the
model can collect them in a lower basin. Water is counted as drained only after
leaving the lower world boundary, not upon crossing a ledge. Full parcel capacity
holds water upstream. This is a fixed-down, unit-depth approximation, not a general
fluid solver. Standalone solid blocks do not collide with one another; crossing water
streams use the engine's existing bounded mixing.
Player-mode Meltdown uses rigid cells and the player's existing floor instead;
its contact, liquid conversion and resource bounds are described below.
Shared surface-edge heights replace the staircase with connected trapezoids,
preserving total area over each continuous wet, flat run. Dry gaps and bed steps
are not bridged. Ribbons taper with acceleration and are clipped to the drain
channel, when one is present, instead of having their corners pushed onto the banks.
Responsive-panel outfalls follow their moving lips without a fixed channel. Splash drops use
the outer screen walls instead of the narrow drain channel. Compact water parcels
have area-preserving rounded outlines, including at the top of their flight.
These are bounded
convex polygons supported by both existing render paths, not a new fluid solver.

Reform cleanup is accounted separately from drainage. Preview replacement,
resize and restart drop the entire event-local representation. This does not
depend on destructible terrain. See [the water design](design/water.md) for model
limits, performance measurements, and the optional buoyancy/displacement experiments.

To inspect a stepped basin spilling into a closed collecting pool, use the
development-only override below, then select **Pause → Settings → Events →
Meltdown → Play**. It replaces Meltdown's material source for that process;
normal startup is unchanged, and no extra launcher scenario or setting is added.
The optional preview also includes an orange floating box, yellow floating ball,
and dense red sinking box. These are real Rapier bodies with one-way buoyancy
and drag; they do not displace water or make waves. Normal Meltdown remains
body-free. The preview's banks are shared between drawing and physics geometry.

```sh
SPACEWARS_CLOCK_WATER_LAB=1 cargo run --release -p engine-client -- --scenario clock
```

For the next experiment, set `SPACEWARS_CLOCK_WATER_LAB=displacement` instead.
This uses a closed tank with a controlled orange box that lowers into the water
and withdraws, raising/lowering the mean level and producing ripples. A yellow
buoyant ball shows the response; the dashed line marks the original water level.
`displacement-control` runs the same geometry and motion with displacement off.
The box is kinematic and the ball remains one-way coupled. This is a bounded,
single axis-aligned box/flat-tank approximation, not a watertight flow obstacle
or full body/fluid solver. Both tank modes use three bodies and five colliders,
and reclaim the water during normal event recovery. See the
[displacement model and benchmark commands](design/water.md#closed-tank-displacement-experiment).

`SPACEWARS_CLOCK_WATER_LAB=floating` drops a freely moving orange box into that
tank: the box now changes the water, and buoyancy from that water acts on the
same box. `floating-control` disables its displacement for comparison; `sinking`
uses a denser red box that settles on the floor. Rotation is solver-locked for
this first axis-aligned binding, while translation remains free. The yellow
ball remains a one-way observer. These modes retain the same three-body/five-
collider budget, preview controls and cleanup lifecycle. See
[dynamic feedback, tests and limitations](design/water.md#dynamic-box-feedback).

`SPACEWARS_CLOCK_WATER_LAB=rotating` uses the same tank with the orange box
tilted and spinning at spawn, with rotation unlocked. Its changing orientation
now displaces water too; buoyancy and drag determine how it rights itself.
`rotating-control` preserves the same initial motion but disables displacement
feedback. The original locked modes stay available for comparison. Small rocking
can remain during this short preview; longer settling and off-center-impulse
tests are described in [rotating box feedback](design/water.md#rotating-box-feedback).
These remain single-box, closed-tank experiments, not sealed flow barriers.

`SPACEWARS_CLOCK_WATER_LAB=multiple` adds a second box and enables displacement
for all three bodies, including the ball. Overlapping hulls count their combined
occupied area only once; Rapier still handles their contact and rotation.
`multiple-control` retains the same bodies without water-level feedback.

`SPACEWARS_CLOCK_WATER_LAB=spilling` puts those three dynamic bodies in an upper
basin filled to a lowered right-hand rim, with an empty collecting pool below.
Entry raises the surface and pushes water over the rim; that liquid stays in the
collector even as the bodies rise again. The red box sinks, while the orange
box and yellow ball float. `spilling-control` has identical initial geometry and
motion but no displacement, so it does not overflow. It uses four bodies/nine
colliders and 128 columns in total. These are still environment-only Meltdown
previews, not new scenarios; normal Clock startup is unchanged. See
[spilling displacement and verification](design/water.md#displacement-driven-spills).

Duck lifts a hinged section of the wooden wall and spawns a yellow pixel duck.
The entrance flap closes flush behind it once clear, and stays closed for the
rest of the visit. Standing on the flap or a validated attachment holds closure
until released. The duck makes two vertical
warm-up jumps, measures its sustained running speed along the entrance runway,
then plays wall-tag across raised platforms and gaps. Each visit independently
selects a seeded course pattern and movement personality. The patterns are:

- **Platforms:** the original two/three randomly spaced raised platforms.
- **Terraces:** low–high–low steps, with seeded height variation.
- **Two-jump:** a small landing platform between two runways. Arrival position
  and speed determine whether there is room for another running takeoff.
- **Shortcut:** a low intermediate platform that can be landed on or skipped
  in one longer jump to the following surface.
- **Parkour:** two challenges between runways at the floor. A long gap needs a
  running jump, and a tower needs a catch and a climb, with a drop as deep on
  its far side. A raised platform that a walking jump reaches can stand in for
  one of them.

Authored patterns keep their runway/gap widths and vary raised heights by ±10%.
All preserve a safe adjacent-platform route for Careful, in both directions.
Parkour's courses are random within what a person's duck does reliably, as
[Parkour courses](#parkour-courses) describes, and its routes may take the
scripted duck's jump from an edge or its climb.
The entrance side is seeded too. Each landing becomes the starting point for the
next planned jump. The opposite
door is entirely hidden for 39 simulation seconds after spawn (warm-up included).
When it appears, the duck finishes its current crossing, turning at the entrance
if necessary, and leaves through the exit. Without a sharing physical event,
the course fades away, restoring the ordinary closed floor; the clock follows
live time throughout. Water can interrupt that dry route as described below.

The duck uses **one dynamic round body** and one fixed body/collider per landing
surface, including the entrance and exit runways: normally **four to six bodies
and colliders**. The course ceiling is seven surfaces plus the duck, with no
joints or growing particle/entity lists. An acceleration-limited movement controller provides
standing, walking, running and grounded jumping. Run speed is 1.4 times walk
speed; the tuned jump height is 50% higher than the original duck's. It slows
near a safe turnaround line inside each edge and reverses through acceleration,
not by reflecting velocity or teleporting the body. The sprite faces its chosen
travel direction independently of the entrance-side course mirroring.

The rule controller measures actual body motion, not the actuator's tuning:
peak height and flight time from two clean vertical jumps, acceleration during
the runway run-up, and a rolling median of up to nine steady grounded speed
samples. Side/ceiling-disturbed jumps are discarded
and retried; airborne, blocked, accelerating and turnaround motion cannot train
the run-speed estimate. The median prevents an isolated speed spike from
becoming a permanent maximum. Warm-up height uses the conservative lower of the
two observations. Calibration then freezes for this course; those observations
remain local to this event instance. Braking and airborne steering use the same
symmetric acceleration-limited actuator as the grounded run-up.

Each Duck event now chooses a **Careful** or **Flowing** personality once at
creation, with a seeded 50/50 choice. It keeps that personality throughout its
warm-up, crossings, turnarounds and exit. Repeated visits can have different
personalities; they do not have to alternate. A separate seeded stream leaves
course geometry, entrance side and the event schedule unchanged, making both
the choice and movement replayable. The personalities can evolve separately
without removing either style.

The **Careful** jumping profile preserves the deliberate stop-and-hop
motion. Its planner reconstructs a ballistic arc from the measured height and flight
time, using its descending intersection with the next platform's height. It
tries at most three inset landing points, checks body clearance along the arc,
and leaves headroom in jump height, speed and acceleration. The duck approaches
and brakes at the takeoff point, jumps from real support, and steers/brakes
toward its target. A landing only succeeds after an actual upward Rapier contact
with the intended surface inside its safe landing interval. The next plan uses
that actual support, not the predicted landing time. Short, long and wrong-surface
landings are counted separately; unreachable plans are refused and retried at
a bounded rate. Gravity and Rapier contacts handle the resulting motion.

Generation checks every adjacent link in **both directions** against conservative
capabilities, with at most 16 candidates before using a fixed fallback course.
This is bounded, course-local planning, not general-purpose pathfinding or
learning a policy. The ordered route and stationary platforms keep it cheap.
The old two-hurdle/pit course
is retained as a regression fixture, not a separate scenario or UI choice.

The **Flowing** jumping profile uses the same body, gravity, jump impulse,
speed limits, calibration and generated course. It considers three takeoff
positions and three landing positions, carrying constant horizontal speed through
flight and touchdown. A two-link lookahead scores the approach/flight time of
the next jump too, preferring landings that leave a running continuation. There
are at most 9 + 9×9 + 9 + 9 = **108 candidate arcs** per planning decision, with at most 120
clearance samples per arc. There is no second physics world or per-frame route
search; the small candidate arrays are stack allocated.

Both takeoff and landing retain room to brake safely. At launch, the planned
arc is re-anchored to the actual position and checked again; after contact, the
next decision uses actual support/velocity, not the prediction. If a running
takeoff is unavailable or invalidated, Flowing falls back to the **unchanged
Careful hop**. Edge landing candidates include a tick of launch-position margin
so a slightly early actual takeoff does not immediately invalidate the landing.

Flowing also considers skipping **one** intermediate platform. It compares the
direct jump's estimated approach/flight time with the two adjacent links,
requiring at least a 5% saving when a running route exists. The existing fallback
penalty is used for a non-running continuation; this is a bounded heuristic,
not a globally optimal route search. The entire arc must clear the intervening
platform and leave braking room on the destination. Unavailable/obstructed
shortcuts are refused. Jump strength is unchanged. A linked pair of jumps always
has real ground contact between them: this is **not an airborne double jump**.
Moving platforms, variable-height jumps and longer searches remain future work.

When neither profile can plan a link, both try two moves that a plain jump
lacks. A gap too wide for running speed, or a drop onto ground right below
the edge, takes a **jump from the edge**: the duck runs at up to a sprint, half
again its running speed, and takes off half a radius from the edge at the
speed it holds through the flight. It aims to land half a radius inside the
landing's margin even if it takes off a tick early, and it needs room to reach
its speed before the edge and to stop after landing. Once it can no longer stop
before the edge it is committed, and without room to reach its speed it backs
up first. A step too high to jump onto takes a **climb**: a standing jump that
stops 1.3 radii short of the wall while the duck's middle is less than 1.7
radii below the top, in reach of the edge before the body can touch the wall.
The automatic ledge catch then takes the edge and climbs it. A planned climb
is not a near miss, so the near-miss limit of three attempts a visit and their
cooldown do not apply to it.

To compare profiles, use the same `--seed` and preview sequence:

```sh
# Normal operation: a seeded mix, chosen once per Duck visit.
cargo run --release -p engine-client -- --scenario clock --seed 42

# Force the original deliberate hop for comparison.
SPACEWARS_CLOCK_DUCK_PROFILE=careful \
  cargo run --release -p engine-client -- --scenario clock --seed 42

# Running jumps where the course leaves enough room; careful hops elsewhere.
SPACEWARS_CLOCK_DUCK_PROFILE=flowing \
  cargo run --release -p engine-client -- --scenario clock --seed 42

# Revisit a specific test course with the trajectory overlay.
SPACEWARS_CLOCK_DUCK_PROFILE=flowing SPACEWARS_CLOCK_DUCK_COURSE=two-jump \
  SPACEWARS_CLOCK_DUCK_DEBUG=1 \
  cargo run --release -p engine-client -- --scenario clock --seed 42
```

The environment override is read when creating/restarting the Clock scenario;
`careful` and `flowing` force a personality, while unset, `mixed`, or unknown
values use the seeded mix. It is not a persistent menu setting. Changing the
override requires relaunching the process. Standard benchmark mode remains
pinned to Careful on the original Platforms pattern. The course override accepts
`platforms`, `terraces`, `two-jump`, `shortcut`, or `parkour`; unset, `mixed`, and unknown
values select a seeded pattern. Play Duck from Pause → Settings → Events after
launching. Use `shortcut` in the last command to watch platform skipping, or
switch the personality to `careful` to watch the adjacent route on the same course.
These overrides are independent and do not change event scheduling.
The seeded physics comparison below
exercises both profiles.
The upright pixel sprite follows its round physical hull. The hinged wooden
doors are rigid kinematic surfaces in the same mechanics world. Their shared
description supplies the visible rail width, hinge, angle and physical footprint
in both orientations. At most two door bodies/colliders exist, with stable
identities during a visit; closed panels leave no horizontal collider behind.
A small pin at the top and the exposed cut edge make the hinge visible.

Standing contact or a valid nearby attachment holds a pending closure. A bounded
swept-box check also stops closure before it enters the duck's hull. Once clear,
the flap resumes from its held pose at the ordinary rate, without catching up to
an expired deadline. An empty exit stays open until the visit ends. Ordinary
jumps inherit the supporting point's current physical velocity. The flaps have
no spring response or extra jump bonus; [#474](https://github.com/aortez/space-wars/issues/474)
records that future experiment. Shared ledge mechanics support
[player controls](clock-duck-player-ledges-validation.md) and an
[occasional automatic pull-up detour](clock-duck-flap-detour-validation.md).

The public duck diagnostics include `flaps` in entrance/exit order, reporting
requested/actual opening, hinge, angle, body ID, motion and any standing,
attachment or obstruction hold. Older payloads may omit this additive field.
[Rigid-flap validation and target-size captures](clock-duck-flaps-validation.md)
cover standing, jumping, delayed closure, shared ownership and cleanup.

`SPACEWARS_CLOCK_DUCK_FLAP_DETOUR=direct-landing` selects the separate
[direct-landing experiment](clock-duck-direct-flap-validation.md) on those
occasional visits. It uses ordinary jumps to reach the narrow upper edge of a
nearly closed flap, perches briefly, then returns to the course. Default visits
retain the pull-up route; the experiment does not change saved settings.

An open exit becomes the automatic duck's destination, even behind it. A
committed jump or climb finishes first; a grounded duck within one body length
of tagging the opposite wall gets at most 0.75 seconds to finish that tag before
turning. Normal acceleration, recovery and visit deadlines still apply. See
[exit-priority validation and captures](clock-duck-exit-validation.md).

This close-up uses the production renderer at half speed, with the camera moved
to the entrance of the 800×480 layout:

![Hinged wooden wall flap opening and closing](screenshots/clock/hinged-wall-entry.gif)

Regenerate full frames and entrance close-ups for all four fixture layouts:

```sh
SPACEWARS_CLOCK_DOOR_ARTIFACTS=/tmp/clock-doors \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  duck_course_reaches_both_render_paths -- --quiet
ffmpeg -y -framerate 15 -pattern_type glob \
  -i '/tmp/clock-doors/hinge-800x480-*-detail.png' \
  -filter_complex '[0:v]split[a][b];[a]palettegen[p];[b][p]paletteuse' \
  -loop 0 /tmp/clock-doors/hinged-wall-entry.gif
```

Phases are `opening`, `running`, `exiting`, and `resetting`. A fall or a runner
still blocked at 67.5 seconds enters reset; successful exits normally occur sooner.
`exiting` starts when the door appears, even if the duck is still heading toward
the entrance before its final return crossing.
Reset immediately removes the actor and releases attachments. The flaps finish
closing within the half-second reset; unless an event still holds the arena, the
visit then lets its claim go, and the world goes too unless residents keep it.
The course fades over that half second and keeps the
last outcome until the fixed 68-second visit envelope ends. Rain/Falling/Meltdown
retain their course/material until their own cleanup. Resize finishes both the
visit and the event, and restart ends the run; compatible previews preserve the
visit. The visiting duck has a fixed radius of
1.36 m. Wider rooms increase running speed and horizontal course spacing.

The duck's moves were made for a pull of 50 of its radii a second squared, at
which it moves at its full pace. At the room's pull, 18 m/s², they keep their
shape and slow as a fall does, as those of the
[duck at the board](#the-duck-at-the-board) do: its speeds go as the square
root of the pull, its accelerations as the pull, and its stunts' windows, its
doors' swings while it is in, the reach of its plans and a player's dive last
as long in its own time. It moves at 0.51 of its full pace, so the visit and the wait for its exit, made as
35 s and 20 s at its full pace, last 68 s and 39 s on every display. Its plans check an
arc as often along it as at its full pace. The entrance's opening, the fades
and the reset keep their ticks, and once the duck has gone its doors close as
fast as at its full pace.

This implements the calibrated movement, wall-tag, generated courses and
platform-landing portions of [#69](https://github.com/aortez/space-wars/issues/69).
For an optional planning overlay, start the client with:

```sh
SPACEWARS_CLOCK_DUCK_DEBUG=1 cargo run --release -p engine-client -- --scenario clock
```

Use **Pause → Settings → Events → Duck → Play**. Cyan marks the planned takeoff,
purple dots show the estimated body-center arc, and green marks the landing.
This environment-only diagnostic is off by default, is not saved in settings,
and does not alter the simulation. Normal benchmarks leave it off.

All durations use fixed 60 Hz simulation ticks, so pause freezes the event and
its schedule. The strict `clock trigger` command requires unpaused, synchronized,
idle Clock gameplay. It bypasses automatic enablement and per-kind reuse delays, but not
the shared busy/cooldown guard. Previewing does not enable an event or change
the selected profile.

### Parkour courses

A Parkour course puts two challenges between runways at the floor. Each
challenge but the last ends on a rest platform 12 to 16% of the course wide,
and the far runway starts within 80% of the way across. The pair is a long gap
then a tower, a tower then a long gap, two towers, or a long gap or a tower
before or after a hop:

- A **long gap** is 19 to 21% of the course wide, between surfaces less than
  0.6 radii apart in height.
- A **tower** stands 5.5 to 6.5 radii above the surfaces on both sides and is
  6 to 10 radii wide on top. The gap on each side is up to 6 radii, and three
  times in ten there is none, so the tower rises straight from the surface.
- A **hop** is a platform 0.7 to 2.6 radii high and 8 to 12% of the course
  wide, with a gap of 4 to 6% on each side.

Gaps and widths scale with the course, as the duck's speed does, and heights
scale with the duck. The bands sit inside what a person's duck does reliably,
measured with player inputs on a course a hundred radii wide, the size of
training's 800×480 layout. A brain's duck moves by the same pushes. A gap
counted as cleared reliably when at least 8 of 12 takeoff points, from half a
radius past the edge to 6 radii before it, reached the far side:

| Move | Measured |
| --- | --- |
| Walking jump on the level | 17.3 radii long, 4.4 radii high, 52 ticks at the duck's full pace |
| Running jump on the level | 26.0 radii long |
| Walking gap, cleared reliably | 16 radii level, 14 up 2, 12 up 3, 10 up 4 |
| Running gap, cleared reliably | 24 radii level, 22 up 1 or 2, 20 up 3, 18 up 4 |
| Running jump after a run-up from a standstill | 22.5 radii after 3, 24 after 5, 25 after 9, 26 after 11 |
| Plain jump onto a step | some reach 5 radii, none 5.5 |
| Catch and climb, pushing at half to seven tenths | 5.5 to 6.5 radii from a gap of up to 6: 16 to 30 of 37 takeoff points a quarter radius apart; 7 radii: 11 to 15; 7.5 radii: none |

So a walking jump never clears a long gap, and a running jump needs the 8
radii of run-up or more that the runways and rest platforms give on either
side. No plain jump lands on a tower. A catch at full running speed into a far
ledge fails, and a full push catches from far fewer takeoff points than half a
push.

The scripted duck takes a long gap with a jump from the edge and a tower with a
climb. Generation checks each course in both directions against its planners,
with a jump 4.3 radii high and 0.85 seconds long at the duck's full pace; the
duck measures 4.455 radii and 52 ticks of itself at its full pace, at every
aspect. A course that fails is drawn
again, up to sixteen times, before the fixed fallback course. Only Parkour's
check allows a jump from the edge or a climb, so the other patterns' courses
are unchanged.

## Live controls

Press **Start** on the controller, **P/Esc** or **C/F1** on the keyboard, or tap
anywhere on the running clock face to pause the Clock and open its pause menu.
A tap opens it on release; the opening tap cannot select a menu item. No
permanent button is drawn over the clock. Automatic and manual launches use the
same inputs: pressing action buttons does not return to the launcher.

The menu opens on its first page each time. Its header tells the time now, from
the source the face takes it from and in the face's format, since the paused
face stands still. The page holds **Resume**, **Play as…**, **Invite…**,
**Events…**, **Settings** and **More…**. Settings holds the Clock's settings
pages (see [Clock settings pages](#clock-settings-pages)), and More holds
**Controls**, **Restart**, **Return to Launcher** and **App Settings**.
D-pad/left stick or arrow keys move selection; A/Enter selects. Left/right
changes a setting's row. B/Esc goes back a page, and from the first page
resumes. Start resumes from any page without previewing. C/F1 shows the
controls help over any page, and closes it again.

Play as, Invite and Events choose what happens next. **Play as** is for
Player 1 each time the menu opens, and left/right on its **Seat** row choose
Player 2. It lists the duck, and **Stop playing** while that seat plays it.
**Invite** lists the visitors that come in by themselves: the duck, the crow,
the spider and the chess birds. **Events** lists every other event. Each row
says what its choice would do now: Join or Take control for the seat's duck,
Invite or Start, Replaces and the event under way when it would end that
event, or Busy or Unavailable when it can't happen, with the reason under the
rows. A or a tap asks the Clock, and play resumes once the Clock has made the
choice. Otherwise the scene stays as it was, and the menu stays open and says
why.

| Page | 800×480 | 1024×768 | 480×800 |
| --- | --- | --- | --- |
| First | ![The Clock's pause menu, with the time in its header, 9:34 PM: Resume, selected, then Play as…, Invite…, Events…, Settings and More…, each with what it holds, at 800 by 480](screenshots/clock/pages-800x480-pause.png) | ![The Clock's pause menu, with the time in its header, 9:34 PM: Resume, selected, then Play as…, Invite…, Events…, Settings and More…, each with what it holds, at 1024 by 768](screenshots/clock/pages-1024x768-pause.png) | ![The Clock's pause menu, with the time in its header, 9:34 PM: Resume, selected, then Play as…, Invite…, Events…, Settings and More…, each with what it holds, at 480 by 800](screenshots/clock/pages-480x800-pause.png) |
| Play as | ![Play as, for Player 1, while rain falls: the Seat row, then Duck, selected, which would join the rain, and Back, at 800 by 480](screenshots/clock/pages-800x480-play.png) | ![Play as, for Player 1, while rain falls: the Seat row, then Duck, selected, which would join the rain, and Back, at 1024 by 768](screenshots/clock/pages-1024x768-play.png) | ![Play as, for Player 1, while rain falls: the Seat row, then Duck, selected, which would join the rain, and Back, at 480 by 800](screenshots/clock/pages-480x800-play.png) |
| Invite | ![Invite while rain falls: the duck, selected, would replace the rain, the crow would come, and the spider and the chess birds are busy, at 800 by 480](screenshots/clock/pages-800x480-invite.png) | ![Invite while rain falls: the duck, selected, would replace the rain, the crow would come, and the spider and the chess birds are busy, at 1024 by 768](screenshots/clock/pages-1024x768-invite.png) | ![Invite while rain falls: the duck, selected, would replace the rain, the crow would come, and the spider and the chess birds are busy, at 480 by 800](screenshots/clock/pages-480x800-invite.png) |
| Events | ![Events while rain falls, Falling selected: each event would replace the rain, and Rain would start over, at 800 by 480](screenshots/clock/pages-800x480-start.png) | ![Events while rain falls, Falling selected: each event would replace the rain, and Rain would start over, at 1024 by 768](screenshots/clock/pages-1024x768-start.png) | ![Events while rain falls, Falling selected: each event would replace the rain, and Rain would start over, at 480 by 800](screenshots/clock/pages-480x800-start.png) |
| More | ![More, with Controls selected, then Restart, Return to Launcher and App Settings, and Back, at 800 by 480](screenshots/clock/pages-800x480-more.png) | ![More, with Controls selected, then Restart, Return to Launcher and App Settings, and Back, at 1024 by 768](screenshots/clock/pages-1024x768-more.png) | ![More, with Controls selected, then Restart, Return to Launcher and App Settings, and Back, at 480 by 800](screenshots/clock/pages-480x800-more.png) |

**Play** on the Events page of Settings asks the Clock for that event, and play
resumes once the event has begun. When it cannot begin now, the scene stays as
it was, and the menu stays open and says why under the rows until the selection
moves. The Clock still records the refusal, so a chess visit turned away
shows in `clock state`.
Menu and host keyboard shortcuts use Slint's backend-neutral input path on both
desktop and LinuxKMS; physical gameplay key bindings for other scenarios are
unchanged.

Press **N**, the gamepad's **right shoulder**, or Picade's **upper-right blue
button** (HAT Button 3 / West) for **Next Event**. Each fresh
press cycles forward through enabled, currently compatible events in catalog order
(including Digit Slide), starting after the last event that ran. It uses the same clean replacement
path as Play in the pause menu, including recovery of the current event's physics and
floor. Holding does not repeat; menu/launch handoffs require released controls.
The event name appears for two seconds of simulation time. Off disables automatic
scheduling, not this manual action. Individual disabled events are skipped;
if all are disabled, a brief “No events enabled” notice replaces no event.
During any duck visit it cycles Falling, Color Cycle, Meltdown, Marquee, Digit Slide, Rain and Crow without
replacing the duck. If all enabled events need the arena, a brief notice asks
you to wait for the duck to leave (or take control and dismiss it). Another Crow
admission waits for its existing visit to end. During a spider visit it cycles
Color Cycle and Digit Slide, the events that keep the digits where they are,
and a request for any other reports that the spider is visiting; another
Spider admission waits for its visit to end, and the spider itself waits for a
duck, a crow or an event it would not keep live. While the birds are at the
chess board, Next has them pack up and starts nothing until they have gone
([When the birds come](#when-the-birds-come)). Preferences are unchanged.
During Game of Life, Counting Sheep or Calendar, Next returns to the live
scene. In the
[Clock action protocol](#public-controls-and-synchronized-captures), `NextEvent`
(kind 6) has no payload after the version prefix.
Physical cabinet mappings are documented in [Picade controls](picade.md).

### Player-controlled duck visits

Press **D** on the keyboard, **North (Y)** on a gamepad, or the Picade's
**bottom-right blue** button to start a visit or take over the automatic duck
already on screen. Press it again to dismiss your duck. While the birds are at
the [chess board](#when-the-birds-come), it brings no duck and says what they
are doing.
**Left/Right** or the joystick moves; **Shift** or **South (bottom face)** runs;
**Space/Z** or **East (right face)** jumps/swims. Those face buttons are printed
B (Run) and A (Jump) on the Nintendo-layout SN30 Pro, regardless of its USB name.
Picade 2's **bottom-left pink** runs and **bottom-middle yellow** jumps/swims;
use device remapping for a differently wired cabinet. **Down** on the keyboard,
D-pad, or stick dives for up to four seconds of downward strokes at the duck's
full pace, 7.8 s on the three displays. Release at the surface for half as long
to fully recover. Keyboard belongs to
P1; the gamepad that starts the visit owns it (P1 or P2). The other controller
cannot move or dismiss that duck. Pause/Next Event remain shared host controls.
Release movement, Run, Jump and Down after starting or resuming before taking control.
Touch still opens pause; this first slice does not add touch movement buttons.

This is one player duck in the existing Clock, not another launcher scenario.
Its visit is separate from the timed event scheduler. Starting during Falling,
ordinary Meltdown or Rain joins the current arena without resetting the event,
its moving objects, water, floor or event ID. An active visual event continues;
starting from idle opens a seeded course. With an automatic Duck already present,
the button takes control of that same visit; only developer water-lab previews are
recovered/replaced. The player's duck has the **same gravity, jump impulse and
circular body shape** as the Careful/Flowing AI, whose brains, movement and
automatic event duration are unchanged. Its move is a push rather than their
speed target. On the ground the push works against drag, which grows with
speed, and the floor's friction, which does not. A full stick/D-pad push
settles at the automatic duck's running pace, and holding Run raises that to
**1.5×**; a partial push settles lower. A push under about a tenth of full
(9%, or 6% with Run) cannot move a standing duck, and a duck that nothing
pushes stops from a run within half a second at its full pace. In the air the
push and drag act at a fifth of their strength, so a jump keeps its speed while
a full push holds, and steers slowly. The push, the drag and the friction keep
their shape at the duck's pace, as its other moves do. Jump height is
unchanged, so a running jump covers more distance. The
duck turns to face a push that moves it; on the floor, a push too weak to beat
the friction leaves it facing as it was. A brain that trains the duck plays
by the same rules. Horizontal input is screen-relative even when the
entrance/course is mirrored. A physical
rear wall keeps the player in view. The opposite exit appears after entry closes;
walk through it to finish. Missing a gap ends the visit too.

A gap a little narrower than the duck can still wedge a player's duck between
the floor's corner and the next platform's side, but when opposing contacts pin
the duck against gravity and arrest its fall, the duck counts as grounded so a
fresh jump frees it (and the brain's polar observation reports the same
grounded state). Falling past a gap's lips, departing contacts, and vertical
chimneys without upward support never grant midair or wall jumps. The automatic
duck jumps such gaps; on the courses of seeds 0 to 119 from both entrances, 106
of 480 visits met one, and it always exited.
([#918](https://github.com/aortez/space-wars/issues/918))

**Taking over an automatic duck:** The existing course, body/collider, mass,
position, velocity, contacts, facing, jump count and entrance animation all stay
intact, including mid-jump or mid-swim. The timed event slot and its clock are
untouched: taking control never restarts or retires a concurrent Rain. The player owns the same
visit thereafter, so compatible events can run alongside it. A closed exit
starts opening within 44 ticks (after entrance opening if still entering); an
already-open exit stays open. The bot's 68-second timeout no longer applies.
If the duck has already fallen or exited and is fading out, the button instead
starts a fresh visit. A second press dismisses; it does **not** hand control back
to the bot.

Both controllers now share screen/world-space physics and the same buoyant
circle from spawn. Course planning still uses entrance-relative observations;
the Careful/Flowing decision algorithms are unchanged. Takeover switches the
command source and adds the player's entrance safety wall, not a replacement
physics world. Dry automatic visits still have one dynamic body and do no water
queries. Tests cover both entrance directions/profiles, opening/running/jumping/
exiting, exact body/contact continuity, the air's drag after an airborne takeover,
controller-neutral gating, event composition and cleanup. Raster captures compare the takeover frame
pixel-for-pixel on Picade, HyperPixel and portrait layouts.

**Ledges:** Hold Jump to catch a reachable course edge or door-flap tip. Release
Jump to keep hanging, then press it again to pull up. Down drops and takes priority
over Jump while attached; release Jump before trying another catch. A full grip
holds on for four seconds at the duck's full pace, 7.8 s on the three displays,
and the duck lets go when it runs out; climbing spends none. Standing for half
as long refills a spent grip, and a yellow meter above the duck shows what is
left, above the dive's when both show. A spent grip cannot
catch. There is no sideways shimmy. Real support loss or disruption still
releases the duck. A held catch/climb input never becomes an automatic ground jump.
Taking over a hanging duck retains its anchor; a committed safe climb can finish.
Pause, disconnect and takeover retain the usual neutral-input gate.

A fresh **grounded** press is required for a land jump: no held-button auto-hop, opening
jump buffer, landing buffer or mid-air extra jump. Inputs carry the visit ID and
controller seat, so old/other-player actions cannot drive a new visit. There is
no 68-second player timeout. The dry visit has at most **nine** bodies/colliders,
including course surfaces and rear wall, with no growing history or entity list.
Dismissal/fall/exit releases character physics immediately. Ordinarily the course
fades for 30 ticks; concurrent Rain, Falling or Meltdown retains the shared arena until its own cleanup.
Resize, restart and launcher return also clean up.
Next Event and compatible menu previews keep the duck. Live readings and format changes continue; pause freezes
the duck, course and feedback.

**Event overlap policy:** Color Cycle, Marquee and Digit Slide run alongside the
player, including automatic minute transitions. Starting, replacing or finishing
an event does not reset the duck, its controls or its physical course. Finishing
the visit likewise does not end a concurrent animation. Marquee transforms/fades
only the clock face, never the player/course.

**Rain on the player course:** Spawn a duck, then select Rain (Next Event or a
preview), or let the scheduler select it. Water collects on the actual course
slabs and lit digits, spilling through the real gaps. The course stays fixed;
standalone Rain's responsive panels and passive rubber duck are not created.
The player's low-density circle uses existing pool buoyancy/flow drag, in the
same screen coordinates as water. Grounded/dry movement is unchanged. While
floating, left/right supplies bounded paddling acceleration; neutral does not
brake away the current. Run boosts paddling acceleration by 1.5×. While at least
20% immersed and not grounded, Jump gives a bounded upward swim stroke. Holding
repeats at most once per 18 simulation ticks (0.3 seconds) at the duck's full
pace, 35 on the three displays; releasing/mashing cannot reset that cooldown.
At its full pace each stroke adds at most 12 body radii/second and never adds
upward speed beyond 15 radii/second. Existing faster collision/flow
motion is not clamped. A held stroke does not become a ground jump on landing.

Down supplies enough bounded downward acceleration to overcome the existing
0.45-density hull's fully submerged buoyancy. A visit starts with 240 ticks
(four seconds) of downward strokes at the duck's full pace, 467 on the three
displays; input does not accelerate downward beyond eight body radii/second at
its full pace. Releasing Down or exhausting the allowance restores
ordinary buoyancy. Jump takes priority over Down. A small blue meter above the
duck shows the remaining allowance; orange marks recovery after exhaustion.
Release Down at the surface (at most 55% hull immersion) to recover two ticks
per simulation tick, or in half a full dive's time from empty. Underwater releases do not
refill it, and an exhausted dive must fully recover before restarting. This
is a stroke allowance, not an oxygen/death mechanic; a solid ceiling can still
block ascent, so paddle out from underneath it or use Jump/swim to assist.
Neither control adds wet movement on land/in dry air. Shallow water with solid
footing retains fresh-press ground jumps. No bot strategy, pressure simulation,
body, or per-tick allocation is added by the dive control. Water can carry an
unattended duck into a gap, producing the ordinary fall/exit lifecycle.

Rain steps water once before the one player mechanics world applies its water
forces and steps. Coupling is **one-way buoyancy/drag**, not displacement,
pressure, parcel/duck collision, or a second fluid simulation. Water and rendering
derive from the same immutable course slabs; geometry is copied only at visit/event
boundaries. No per-tick geometry allocations or second Rapier world are added.
At most seven course pools plus 216 digit pools use at most 567 water columns and
the existing 1100-parcel budget. Starting/replacing/ending Rain preserves a live
duck; dismissing/falling/exiting preserves Rain and its course. A new visit can
reuse that wet course. Rain finishing with no player releases the last floor claim.
**Joining ordinary Rain:** Starting a visit during an existing shower uses its
sloping panels rather than replacing them with an obstacle course. The shower's
ID, phase, material ledger and water geometry do not change. If Rain already has
a live passive duck, its position and linear velocity transfer to the player;
the old world is dropped first. The player still uses its round, upright-rendered
character hull, not the passive duck's rotating box. A resting box may need a
small upward clearance adjustment for that new hull. Otherwise the character
enters from its door above the current water/panel surface. No further passive
duck spawns during that shower, even if the player dismisses or falls out.

The responsive player world has **four bodies/four colliders**: two persistent
kinematic panels, the rear wall, and the character. Rain advances its actuator
and water once, then the player copies the small allocation-free floor state and
updates those panel targets before stepping the one mechanics world. Ground
movement/jumps use support-relative velocity so panel motion is inherited. Dry
seams do not request drain opening; an occupied open passage holds clearance
until the whole character has left the visible arena. There is no surface
snapping or attraction to the drain. Drowning/damage is not introduced.

When Rain finishes or is replaced, the player retains the last panel state and
the same bodies, and the floor gently closes using the existing rate/clearance
rules without allocating a dummy water world. A later shower builds its empty
pools at that retained pose; it does not snap the panels back to horizontal.
This is still one-way buoyancy/drag. Meltdown can also reuse these retained panels;
new automatic AI Duck visits wait until the player leaves.

**Falling alongside a player:** Falling is available to the automatic schedule,
Next Event, previews and CLI triggers during a visit. Its lit bars and AM/PM
letters are inserted as a bounded, separately owned body batch into the player's
existing Rapier world, on either a fixed course or retained responsive panels.
There is no second overlaid simulation, duplicate floor or contact approximation.
Bars push the character and can become real standing/jumping surfaces; grounded
movement/jumps inherit the supporting body's point velocity. No damage, crushing
or invincibility rules are introduced. A knock into a gap can still end the visit.

The shared world steps **once** per fixed tick, including entry, reset and the
event's first/final ticks. The duck and Falling's bars fall at the room's
pull, which the world keeps. The batch adds at most **30 bodies / 239
colliders**, for a total of at most **39 / 248** with the largest course.
Classic retains its 119-collider batch limit. IDs occupy separate bounded
namespaces; geometry and the body-ID list are allocated at event boundaries,
not rebuilt each tick. Rendering reads the same body poses used for contacts.

Dismissal, falling out or walking out removes only the character. The visit's
claim stays with its terrain while Falling holds the arena, so the remaining
bars keep moving on the same ground until completion. A new visit takes that
claim back with a fresh controller/session ID; it does not reset the bars, floor
or event clock. An occupied arena stays opaque.
After 456 falling ticks the event removes **only its batch** before the 195-tick
visual reformation, so there are no invisible bars flying back through the duck.
A duck formerly standing on a bar becomes airborne normally. Finishing or
replacing Falling preserves a live player. If no character remains, the
visit's terrain goes with Falling's claim, and the world goes too unless
residents keep the arena.

**Joining standalone Falling:** The existing Rapier world moves into the player
arena intact, retaining every body, collider, contact, mass, pose and velocity.
The two original floor banks and side walls remain; no obstacle course appears.
World gravity stays the room's, which the duck and the bars fall at. The
move is a
bounded, one-time change, not a second simulation or per-tick reconstruction.
The duck exits at the visible far door's threshold, before its backing wall;
both walls remain physical for the falling bars. Joining during reformation
creates only the original terrain, never resurrecting the visual-only bars.
The retained drain arena has at most **35 bodies / 124 colliders** with the duck
and all bars/letters, and **5 / 5** afterward. It can host later Rain/Meltdown
events on the same real banks and gap.

Regression coverage includes actual bar/duck impact and grounded jumping, one
world step versus an isolated-player baseline, zero-dt pause, first-frame pose
readback, automatic/Next availability, AM/PM/format changes, both floor types,
dismiss/rejoin, fall/exit, reformation, replacement and resize. Production raster
and vector captures cover Picade, HyperPixel and portrait at five event phases.

**Meltdown alongside a player:** The same seeded release schedule breaks the
face into individual cells, but each released square now becomes one Rapier
body/collider in the existing player world. Waiting cells are not collidable.
Cells collide with one another and can push the duck. Only an actual upward
course/panel contact triggers melting—not another block, the duck, a side wall,
water, or an imaginary floor across a gap. A block fitting through a gap stays
solid until it leaves the visible arena, accounted as exited solid material.
No damage, crushing or drowning is added.

Each melted square becomes three bounded liquid parcels across its footprint
(one for a small AM/PM pixel). They carry its complete area into the existing
water solver, which catches each parcel on the real receiving bed or lets it
fall through a gap. This avoids transferring water straight to a lower platform.
There is no additional impact-spray source in this mode. If the whole footprint
cannot fit the parcel budget, the block stays physical and retries later; no
partial injection or deletion occurs. Colliders disappear on the same tick as
conversion. Pooled water supplies the player's existing buoyancy/current drag
and joystick paddling. The coupling remains one-way, with no fluid displacement
or liquid/block collision model.

The event adds at most **239 bodies/colliders**, for a shared maximum of
**248 / 248** on a course, or **243 / 243** on responsive panels. Classic retains
its 119-cell limit. Water uses
at most **135 course columns** (128 on panels) and **417 parcels**. Metadata is
bounded and compacted in place; local contact queries allocate no history or
world-wide contact list. Each world steps once per fixed tick, including entry,
empty-arena simulation and cleanup. At tick 912 all remaining solid bodies are
removed and explicitly reclaimed before visual reformation; water reclamation
and the latest-time recovery retain the normal 1107-tick envelope.

**Joining standalone Meltdown:** Keep the actual water world, its pools/parcels,
material ledger, floor actuator and event tick. Promote only surviving released
cells to bodies at their existing position, angle, linear velocity and spin.
Unreleased cells keep their original seeded release times and have no colliders
yet; already melted or escaped material is never recreated. Promotion itself
steps neither physics nor water. From then on the blocks interact physically,
so their subsequent motion can differ from the lightweight standalone animation.
Unvisited Meltdown retains the cheaper ballistic path.

An adopted arena's visibility is separate from the new duck's entrance animation.
Its floor cannot blink away if the event ends while the door is opening. Joining
a fading Meltdown smoothly restores the current panel opacity over the 36-tick
entrance, preserving both the first visible frame and the actual panel pose.
Tests cover early/mid/last-tick entry, exact pre/post-join render geometry and
material state, body-motion handoff, calibrated jumping, single stepping,
dismiss/rejoin, subsequent events, deterministic replay and cleanup. Production
raster/vector captures exercise live and late entry on Picade, HyperPixel and
portrait layouts; the world raster is unchanged at the join action itself.

Falling and Meltdown hold the arena the same way. Leaving retains the
exact world for the event; rejoining uses a fresh session without resetting
blocks, water or event time. Finishing/replacing the event removes only its own
material and leaves the player/floor intact. Responsive panels continue their
load/clearance-controlled movement and subsequent dry closure. Standalone
Meltdown and developer water labs keep their existing lightweight simulations.
Regression coverage includes real block/duck and block/block contacts, floor
conversion versus gap escape, capacity deferral, tick-by-tick conservation,
deterministic replay, flotation, exactly one step, all cleanup phases, rejoin,
pause, resize, schedule availability, and live reading/format changes. Raster
and vector captures cover both arenas on all three layouts at seven phases.
The course capture also reproduces a compressed-junction ribbon spike. Merged
spill strips now use the existing compact, area-preserving fallback when their
width is excessive even at both end faces; transport and water accounting are unchanged.

Another Duck admission and developer **water-lab** Meltdown previews are excluded
from automatic selection and Next Event while any duck owns the course.
An incompatible Play preserves both the duck and the current event, and Clock
Controls say why, as "The duck is visiting" or "Player 1 is playing the duck",
and stay open; `clock trigger` rejects it with an explicit
`action-unavailable` reason. Disabled events can still be manually
previewed if compatible. The Off profile and disabled Duck event do not disable
player visits, and playing never changes saved event preferences. Availability
changes use the existing cadence/cooldowns rather than queuing deferred events.

Floor claims are scoped: face-only events claim no floor; the visit and Rain/Falling/Meltdown
release only their own claim, for either course or responsive-panel layouts.
Damage rules and planning around moving digit blocks remain future work.

The scenario actions include `TogglePlayerDuck` (kind 7: one-based player
byte) and `PlayerDuckInput` (kind 8: player byte, little-endian u64 visit ID,
little-endian i16 horizontal intent in -1000..=1000, and 0/1 Jump, Run and Dive
bytes). Version 10 extends the player setpoint and rejects the old version-9
payload instead of silently interpreting an incomplete command. Optional JSON
diagnostics include `run_held`, `dive_held`, `swim_strokes`,
`swim_cooldown_ticks`, `dive_ticks_left`, and `dive_recharging`;
`spacewars-cli clock state` prints them alongside immersion and velocity. The
existing `player_duck.duck.ledge` diagnostics expose phase, support, anchor, rearm
state and catch/climb/release counts; text output includes the ledge controls.

Deterministic movement fixtures use production physics for flat-ground speed
and jump comparisons on Picade/HyperPixel/portrait layouts, a deep pool for
stroke cadence and dive/recovery, shallow-water footing, and a low bank that
requires swimming to get ashore. Run them with:

```sh
cargo test --locked -p scenario-clock movement_tests
cargo test --locked -p engine-client --bin engine-client player_tests::movement
```

Use the existing bounded virtual-controller CLI for device checks:

```sh
spacewars-cli input press north --expect-screen gameplay
spacewars-cli clock state --json
spacewars-cli input press right --hold-ms 300 --expect-screen gameplay
spacewars-cli input press east --expect-screen gameplay
spacewars-cli input press north --expect-screen gameplay
```

`clock state` reports `player_duck` (visit/owner, phase, intent, facing, screen-space
`velocity_milli`, `submerged_milli` and physical state) separately from the AI visit's
`duck`. `player_duck.floor_open_milli` is present for responsive panels (including
dry recovery), and null for a fixed course. `rain.duck_course` identifies the
fixed shared arena; `rain.duck_joined` records passive-spawn suppression, and
the passive `duck_phase` becomes `handed-off` after transferring a live duck.
`duck_spawns` and other Rain duck fields describe the passive actor only, not a
resident visit. Each catalog entry has `blocked_by_duck`, independent of saved
`enabled` and reuse cooldowns; `blocked_by_player` remains the player-only subset.
`automatic_events_suspended` is true only when a duck visit leaves no enabled
compatible events; Off is still reported separately as the profile. `can_trigger`
indicates idle host readiness; check the selected event's restriction too.
The player does not increment the automatic event ID. `clock wait --event duck`
uses the automatic visit's phase/phase tick, even during Rain. Other event waits
refer to the timed animation; inspect `player_duck` for a player visit. `event_id`
still identifies the latest catalog admission, not the resident duck. Idle event
state does not mean the arena is unoccupied.

### Automatic ducks in Rain

Duck admissions now use the same independent visit/arena ownership as players.
There is still **one** character, one mechanics world and one step per tick.
The normal scheduler can choose Rain or another compatible animation during a
visit; there is no extra overlap timer or per-frame random selection. A second
Duck admission is blocked until departure. Per-kind reuse delay starts at
departure, without resetting any concurrently running animation or its cadence.
Calm's usual wait is longer than a visit, so natural overlap is primarily visible
in Demo; manual previews work in either profile.

When submerged, the automatic controller suspends its dry route, discards an
in-progress calibration jump and any stale takeoff/landing plan, but keeps clean
learned capabilities and diagnostic counters. It paddles toward the interior of
the reachable bank beneath/nearest to it, using the same capped acceleration,
buoyancy and current drag as a player. It does not try to swim up high walls,
jump in mid-water, snap to a surface, or cancel flow by assigning body velocity.
At most seven existing course spans are inspected; no second trajectory solver,
per-tick allocations, new bodies or growing history are added.

Wet/dry hysteresis requires 12 consecutive low-immersion grounded ticks before
resuming Careful/Flowing planning from the actual support. Dry jumping decisions
are unchanged. This first policy is conservative **bank recovery**, not swimming
across gaps or planning jumps over moving blocks. A Heavy shower late in a visit can
leave the duck in the water when the 68-second AI visit ends; timeout is
ordinary cleanup, not a successful exit or a fall. The four replayed Heavy
fixtures, with the duck at its full pace and a 35-second visit before
[#894](https://github.com/aortez/space-wars/issues/894), exercised nine wet
interruptions with no falls and four timeouts. A flooded-course fixture and the production
render fixture verify real dry recovery and subsequent landings for both brains
and the supported display layouts.

Schema 15 reports independent `duck.visit` phase/tick, screen velocity and
immersion, plus `duck.navigation.water` interruption/recovery counts, paddling/
recovering tick counts and target bank. Behaviors include `paddling` and
`recovering`. Rain's old player-specific field names are now `duck_course` and
`duck_joined`; use matching CLI/client builds.

```sh
cargo test --locked -p scenario-clock --profile ci autonomous_tests -- --nocapture
cargo test --locked -p scenario-clock --profile ci automatic_duck_paddles -- --nocapture
SPACEWARS_CLOCK_PLAYER_ARTIFACTS=/tmp/clock-autonomous-rain \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  automatic_duck_rain_and_recovery
```

For a deterministic manual check, preview **Duck**, then **Rain** while it is
present. After a few seconds preview **Color Cycle** to remove the water and
watch dry navigation resume. Taking control while it floats preserves the same
body, velocity, water ledger and event phase; input still requires release first.

Local validation (2026-09-23): **1,775 workspace/all-target tests passed**;
the optional 392-paired-course dry personality sweep and real-client Duck
pause/preview/exit/restart workflow also passed. Scoped Clock/common/control/CLI
Clippy is clean. Production raster/vector captures were inspected at 1024×768,
800×480 and 480×800.

Pi validation (2026-09-23): fast-deployed the matching release client/CLI to
`sw-picade-2`, verified both binary hashes and schema 15, and retained Demo/Heavy
Rain preferences and 5% volume. A named Duck admission followed by Rain kept
one visiting actor (`duck_course=true`, `duck_joined=true`, `duck_spawns=0`).
Live telemetry showed a wet interruption and `paddling`; the 1024×768 device
capture was inspected. The kiosk remained healthy with no unexpected restarts
and was left running its normal automatic schedule.

#### Mixed-event regression lab

The tables in this section and the four after it were measured before
[#894](https://github.com/aortez/space-wars/issues/894) moved the duck to the
world's pace, when it moved at its full pace and a visit lasted 35 s.

The follow-up lab uses the real scenario, controller, Rapier and water solver,
with fixed 60 Hz steps and **no renderer, sleep or wall-clock assertions**.
The regular workspace suite runs ten visits: six mixed sequences covering
Careful/Flowing on Picade, landscape HyperPixel and portrait, plus two focused
clear-weather and two collision-recovery cases. They check actual recovery and new landings,
bounded dry inactivity, successful exits in known fixtures, replay and cleanup.
The larger **240-visit sweep is ignored by default** and available through the
manual **Clock mixed-event regression** Actions workflow. Existing PR UI coverage
is unchanged.

All cases start with a Duck admission. Requests are normal scenario previews:

| Sequence | Scheduled previews (simulation ticks after admission) |
|---|---|
| Dry | None |
| Rain | Rain at 100; allow its full lifecycle to finish |
| Rain cleared | Rain at 100, Color Cycle at 700 to deliberately remove water |
| Mixed | Rain at 100, Falling at 700, Meltdown a second after Falling has reformed: at 1411 on the Picade, 1342 on the HyperPixel and 1731 in portrait |

These are authored interruption tests, not samples of the automatic scheduler.
The sweep uses seeds 0, 1, 7 and 42, both personalities, all three layouts, and
Light/Medium/Heavy rainfall (one dry control per seed/personality/layout).
Each visit has an identical replay; every tick compares duck/event diagnostics,
segment poses and resource counts. Water/material accounting, passive-duck
suppression and zero-body/zero-collider/closed-floor cleanup are also checked.
Every case is bounded to 5,580 ticks, a visit and 25 seconds more for event
cleanup after the duck has gone.

Dry and rain-cleared controls must exit from the last bank with dry, grounded
footing and recovery finished. The opening exit flap can knock a duck off its
feet even in a dry room. A dry recovery requires a visible exit and a contact
with the flap in the preceding solver sample. The duck must recover once,
within two seconds at its own pace, without an escape jump. Flowing seeds 0
and 7 exercise this on all three layouts. The focused rain-cleared fixture
uses Flowing seed 7 in a light shower and checks for one lost-support recovery
within one second, also without an escape jump.

Run the small suite or explicitly opt into the sweep:

```sh
SPACEWARS_CLOCK_REGRESSION_DIR="$PWD/target/clock-regression" \
  cargo test --locked -p scenario-clock --profile ci autonomous_tests::mixed -- --nocapture
SPACEWARS_CLOCK_REGRESSION_DIR="$PWD/target/clock-regression" \
  cargo test --locked -p scenario-clock --profile ci mixed_event_sweep -- --ignored --nocapture
```

JSON reports contain stable `case_id`s, outcomes/ticks, the active event and
controller behavior at departure, wet interruptions/recoveries, time since last
recovery, subsequent confirmed landings, peak resource counts and the last live
duck state before reset removes its body. Schema-2 reports also include collision
recovery counters and subsequent landings. Each row's `trace_file` points to a
separate, test-only JSON artifact containing the last **two seconds at the
duck's full pace** before departure (234 live ticks on the three displays):
actual position/velocity, up to eight solver contacts (entity ID, normal,
surface velocity, separation), course support, behavior, jump target and
recovery state. Sampling is post-physics; the behavior/plan is the command decision
that preceded that step. Coordinates are entrance-relative X and world Y; the
artifact includes the static course spans/heights and body radius. Course entity
IDs start at 1000, entrance/exit flaps are 2100/2101, Falling digit bodies at 3000,
and Meltdown blocks at 4000.
The trace has **no production runtime or logging cost**. Files are written once
per case instead of repeatedly serializing the full sweep's contact histories.

The dry-inactivity measure counts ticks
without horizontal travel of one body diameter, excludes water recovery, and
includes ordinary stationary warm-up jumps; it is not by itself a "stuck" verdict.
Partial reports identify completed versus expected visits if a later case fails.
Normal CI uploads the three smoke/recovery reports and traces with `linux-test-timings`; the manual
workflow uploads the sweep report and a short outcome table. Artifacts are kept
for 14 days. Keep baseline/candidate reports in different directories when
comparing changes. To replay a single reported case without the full sweep:

```sh
SPACEWARS_CLOCK_REGRESSION_CASE=picade:42:flowing:heavy:mixed \
SPACEWARS_CLOCK_REGRESSION_DIR="$PWD/target/clock-regression-one" \
  cargo test --locked -p scenario-clock --profile ci mixed_event_sweep -- --ignored --nocapture
jq '.rows[] | {case_id, metrics, terminal_duck}' target/clock-regression-one/mixed-sweep.json
jq '.steps[] | {tick, position, velocity, support, contacts, behavior, recovery}' \
  target/clock-regression-one/mixed-sweep-picade-42-flowing-heavy-mixed.trace.json
```

Baseline (2026-09-23, unchanged controller and 35-second visit limit):

| Sequence | Visits | Exited | Fell | Timed out |
|---|---:|---:|---:|---:|
| Dry | 24 | 24 | 0 | 0 |
| Rain cleared | 72 | 72 | 0 | 0 |
| Rain | 72 | 11 | 1 | 60 |
| Mixed | 72 | 27 | 33 | 12 |

All 33 mixed falls occurred during Falling/Meltdown; a terminal snapshot is not
proof of the precise collision that caused a fall. All 12 mixed timeouts had
recovered and were still navigating. Among the Rain timeouts, 18 were paddling,
28 were in water recovery, and 14 were navigating again. Rain then lasted **42
seconds** including drainage/clearing, longer than a 35-second AI visit; timeout
alone does not show a broken controller. At the world's pace Rain lasts 65.4
seconds on the Picade, 60.8 on the HyperPixel and 86.7 in portrait, and a visit
68 seconds. The longest stationary dry stretch in this sweep was 211
ticks (3.52 seconds). All dry/clear-weather controls exited, so this pass adds
regressions/measurements without extending visits or retuning swimming. Planning
around physical event debris and any bounded wet-time allowance remain separate
behavior experiments. Falls/timeouts in the broader hazard cases are measured
outcomes, not blanket test failures; dry and clear-weather exits are required.

#### Bounded collision recovery

The follow-up controller recognizes an interrupted jump (side/overhead contact),
an unexpected landing, loose-debris support, or loss of support outside a planned
jump. It discards only the transient route, retaining learned capabilities and
the Careful/Flowing personality. `seeking-support` steers toward a known fixed
course span using actual velocity, measured gravity/acceleration, a descending
ballistic intercept and acceleration-limited horizontal reach. Moving-support
velocity is included. The search is allocation-free and scans at most seven
surfaces, at most twice per tick; there is no debris navigation graph or extra
physics step. Stable support, low speed and three clear contact frames return
control to the normal planner. Water recovery retains priority.

A real grounded contact permits **one emergency jump per recovery** if a ledge
cannot be braked on or loose debris provides no reachable walking/falling landing.
Ceiling/side contact inhibits that jump. The same player actuator still limits
speed/acceleration and requires grounding: no midair impulse, teleportation,
collision immunity or visit-time extension. This is reactive footing recovery,
not falling-block avoidance or a guarantee that an estimated landing remains
unobstructed. An unreachable bank remains unreachable.

Clock state schema **16** adds `duck.navigation.recovery`: active/target state,
interrupted-jump/lost-support/unstable-support/wrong-landing counts, successful
recoveries, ticks spent recovering/without a reachable target and escape jumps.
These counters are separate from ordinary planned-landings and water recovery.
The optional field defaults to empty when reading older diagnostics.

Re-running the identical 240-visit matrix on 2026-09-24:

| Sequence | Visits | Exited | Fell | Timed out |
|---|---:|---:|---:|---:|
| Dry | 24 | 24 | 0 | 0 |
| Rain cleared | 72 | 72 | 0 | 0 |
| Rain | 72 | 11 | 1 | 60 |
| Mixed | 72 | 29 | 19 | 24 |

All 168 non-mixed cases retained their exact outcomes **and departure ticks**;
none invoked collision recovery. Mixed falls decreased from 33 to 19, with 76
successful footing recoveries and 14 emergency jumps. The tradeoff is real:
timeouts rose from 12 to 24, and four previously exiting cases now fell. Of the
33 previous falls, 12 now exit and six survive until timeout. This is an aggregate
survival improvement, **not a per-seed monotonic improvement** or a timeout fix.
The longest dry stationary stretch was 152 ticks (2.53 seconds).

Before the centered layout, two specific previously falling cases were required
to recover, make further planned landings and exit: `picade:42:careful:light:mixed` (loose digit debris over
a gap) and `hyperpixel:0:flowing:light:mixed` (collision-disrupted flight). The
original `picade:42:flowing:heavy:mixed` trace remains useful negative evidence:
an overhead impact interrupts a jump, a second impact pushes it off the edge,
and it still falls. Recovering the original route cannot prevent every later hit.

Previous lab-only validation (#109): **1,777 workspace/all-target tests passed**; scoped Clock
Clippy, formatting, workflow parsing and the CI summary generator passed. The
eight normal cases took **0.91 seconds**, and the replayed 240-visit sweep took
**44.50 seconds** on the development host (execution only, not CI guarantees).
Single-case selection was checked both for a valid case and fail-closed rejection
of an unknown ID. No runtime code or Pi settings changed in this lab-only pass.

Collision-recovery validation: **1,892 workspace/all-target tests passed**
(47 opt-in tests skipped), plus the 240-visit paired sweep (**45.82 seconds**)
and the 392-course paired Careful/Flowing stress test (**4.51 seconds**). Strict
scoped Clippy, formatting and 28 CI-harness unit tests passed. Existing missed
landing classification and the six mixed smoke cases remain enforced.

Fast-deployed the release client/CLI to **sw-picade-2 only**. Both installed
hashes matched the bundle (`b504d8bf4ec5…` client, `9d8c8db88d85…` CLI), schema
16 was active, the service reported zero restarts, and a 1024×768 screenshot
and live status showed about 60 FPS/UPS at raster scale 2. During a live automatic
Duck + Falling overlap, telemetry recorded one lost-support recovery (127 ticks),
six confirmed landings and subsequent exit navigation. Demo, Heavy rain and 5%
volume were retained; no OS flash, reboot or other cabinet update was needed.

#### Settled-debris escape

A follow-up fixes a specific zero-steering stall: a duck standing on a digit
body above the center of a course span used to "land" on the imagined floor
underneath it forever. A real-Rapier regression reproduces this without waiting
for event cleanup to remove the supporting block.

After 18 consecutive clear, low-relative-speed contact ticks near its old
target, recovery excludes the supporting body's footprint from landing targets.
The engine exposes a read-only `body_solid_bounds` query over that body's parts
(including local offsets/rotation, excluding sensors), not a world scan. The
duck chooses a clear part of a reachable bank, walks off when possible, or uses
the existing single grounded escape jump. It remembers the chosen side through
takeoff so contact loss or tiny block motion cannot steer it back onto the block
or oscillate between left and right. Stable ground or water recovery clears this
memory. Targets above the debris remain eligible; fully obscured or unreachable
banks do not authorize blind jumps. This is still bounded reactive recovery,
not general navigation through piles of moving debris.

The physical fixture covers both personalities, both entrance orientations and
three block widths. All 12 recover on real course contacts in **47–78 ticks**
(0.78–1.30 seconds), then make a subsequent planned landing while the debris
remains in the world. Additional tests cover removal, transient/pinned contacts,
takeoff memory, water preemption, stable-ground reset and unsafe-bank rejection.

Against the merged #110 baseline, the paired 240-visit sweep retains **239 exact
outcomes and departure ticks**, including every dry/rain-only/clear-weather case.
Mixed results are 29 exits, 20 falls and 23 timeouts. The one changed case,
`portrait:1:flowing:medium:mixed`, recovers but later falls during Meltdown
(tick 1201) instead of timing out (tick 2070). This targeted stall fix is not
an aggregate survival improvement; that remaining hazard case is kept visible,
not removed from the matrix. Existing smoke/recovery exit assertions are unchanged.

Validation: **1,901 workspace/all-target tests passed** (47 opt-in tests skipped),
the 240-visit paired sweep and 392-course paired dry stress passed, as did strict
Clock Clippy, formatting and 28 CI-harness tests. Rapier Clippy is clean with its
pre-existing `collapsible_else_if` warning in `spaceling.rs` allowed; that file is
unchanged. The release client/CLI were fast-deployed to **sw-picade-2 only**;
installed hashes matched the bundle (`824b4d172756…` client, `9d8c8db88d85…` CLI).
Live 1024×768 Clock playback reported 60 FPS/UPS and zero service restarts.
Demo/Heavy rain settings were preserved; no OS flash or reboot was required.

#### Centered-arena regression checkpoint

The centered face, lower floor and canopy emission height change falling-body
and water arrival times relative to the course. Neither duck controller nor
movement tuning was changed. Re-running the same 240 cases against #112 gives:

| Sequence | Visits | #112 exit / fall / timeout | Centered exit / fall / timeout |
|---|---:|---:|---:|
| Dry | 24 | 24 / 0 / 0 | 24 / 0 / 0 |
| Rain cleared | 72 | 72 / 0 / 0 | 72 / 0 / 0 |
| Rain | 72 | 11 / 1 / 60 | 0 / 1 / 71 |
| Mixed | 72 | 29 / 20 / 23 | 30 / 26 / 16 |

Every dry and clear-weather control still exits; all cases retain replay,
resource bounds, material accounting and cleanup checks. Rain-only visits still
have the existing 35-second duck deadline inside a 65-second shower. This visual
change is **not an AI improvement**: some mixed encounters improve, others now
fall, and more rain-only visits time out. No cases were removed from the matrix.

The fast recovery fixtures were reselected for the new physical geometry without
weakening their recovery, subsequent-landing, inactivity or exit assertions:
the six Heavy mixed smoke cases use seed 0 on Picade/HyperPixel and retain seed
42 in portrait. The focused Picade Careful/Light collision-recovery case uses
seed 1 instead of 42; HyperPixel Flowing/Light retains seed 0. All older cases
remain in the full matrix, including Picade seed 42's earlier hit over a gap.
The 12 authored, real-physics settled-debris fixtures still require escape and a
new planned landing while the supporting debris remains present.

Local validation: **1,914 workspace/all-target tests passed**, with 47 opt-in
tests skipped; the 240-visit paired matrix and 392-course paired dry stress also
passed. All 31 Clock client/renderer tests passed, and the production PNGs were
visually inspected at Picade, HyperPixel and portrait sizes. Formatting and
strict scoped Clock Clippy passed. Client-wide strict Clippy still reports
existing lints in unchanged host/render/input/mission files; those are outside
this layout change.

The release client/CLI were then fast-deployed to **sw-picade-2 only**. Installed
hashes matched the bundle (`6a6380792796…` client, `9d8c8db88d85…` CLI), and the
saved-settings hash remained unchanged. Live Heavy Rain reported 59.9 FPS/UPS;
subsequent automatic playback reported 60 FPS/UPS with zero service restarts.
Idle and Heavy Rain screenshots above were captured on the device and visually
inspected; the Rain snapshot includes the floating rubber duck. This was an
automated device smoke check, not a human playtest. No OS flash or reboot was
required, and Demo/Heavy Rain playback was left running.

#### Other shared-visit coverage

Headless model tests cover mirroring, movement, real exits and missed gaps,
grounded single-edge jumping, ownership, pause, cleanup/replacement, and
filtered automatic scheduling, and event/player lifecycle independence. Paired
physics runs verify identical movement/jumps with and without visual animations.
Client tests cover neutral/release
handoffs, backend-neutral keyboard input, controller routing and both production
render adapters. The overlap capture test compares the lower course/duck pixels
against the no-event reference for all three compatible events at 800×480,
1024×768 and 480×800, including fully active Marquee. Export the deterministic
captures (the world PNGs omit Slint's text overlays, which are checked separately):

```sh
SPACEWARS_CLOCK_PLAYER_ARTIFACTS=/tmp/clock-player-visuals \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  player_duck_is_observable_and_renders_through_both_production_adapters
SPACEWARS_CLOCK_PLAYER_ARTIFACTS=/tmp/clock-captures \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  visual_events_leave_the_player_and_course_visible_in_all_layouts
SPACEWARS_CLOCK_PLAYER_ARTIFACTS=/tmp/clock-captures \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  rain_and_player_share_a_visible_course_in_all_layouts
SPACEWARS_CLOCK_PLAYER_ARTIFACTS=/tmp/clock-captures \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  player_joins_live_rain_and_keeps_visible_panels_through_cleanup_in_all_layouts
SPACEWARS_CLOCK_PLAYER_ARTIFACTS=/tmp/clock-captures \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  falling_shares_visible_course_and_moving_floor_in_production_adapters
SPACEWARS_CLOCK_PLAYER_ARTIFACTS=/tmp/clock-captures \
  cargo test --locked -p engine-client --bin engine-client --profile ci \
  meltdown_shares_player_blocks_water_and_floor_in_production_adapters
```

Wet tests cover both course directions, exact slab/gap water geometry, stationary
flotation, current-driven drift, paddling, no mid-water jump, return to dry controls,
real gap falls, automatic scheduling, wet digit changes, dismissal/rejoin and pause/
resize cleanup. Six full Heavy Rain runs station-keep a scripted player on its
entrance runway while checking water conservation and fixed resource bounds.
Responsive-player tests additionally cover joining before/after passive spawn,
motion handoff, moving-panel grounding and jump edges, dry-seam closure, real
drain exits, repeated wet/dry event replacement, pause/rejoin/resize, and three
complete heavy showers followed by dry-floor recovery. Captures verify the same
production raster/vector frames at all three display layouts, including an
active Marquee after Rain ends.

Automatic Clock on `sw-picade-2`: the permanent controls button and automatic-mode
caption are gone; the optional performance overlay remains enabled here.

![Clock face on Picade with no permanent controls button](screenshots/clock/picade-clean-controls.png)

### Clock settings pages

Clock's settings show as the same pages in two menus: **Settings** in the
Clock's pause menu, over the paused Clock, and the launcher's **Scenario
Settings** for Clock. Each opens on a short top page: **Look** and **Events**,
each with a summary of what it holds, then **Back**. Scenario Settings add
**Renderer** and **Raster Scale** after Events, as every scenario's settings
have them, and **Start Game** beside Back. **Look** holds Time, Date, Theme,
Lamps, Afterglow, Fonts and Artwork. **Events** holds How often, then the events under
**Digits**, **Visitors** and **Room**. Each event's row has its switch, or for
Crow, Duck, Marquee, Game of Life, Snow and Rain a choice of Off or one of their values, and in the
pause menu a **Play** button. The line under the rows says what the focused row
does. The rows come from the client's Clock settings table, so a setting added
there appears on its page in both menus.

**Afterglow** keeps a faint reading on the wall during Falling, Explosion,
Coins, Meltdown and Game of Life. It follows the current time, font and colors, even when
the pieces still spell the previous minute. It fades away as the pieces
return. The light adds no physical surfaces or shadows.

**Random** is the default. Each event has a 5% chance of **Constellations**.
**Pinpoints**, **Embers** and **Ghost digits** split the remaining 95%
equally. The choice lasts for the whole event, even across a minute change
or a visitor's arrival. Switching back to Random during an event restores
its original choice.

Choose **Look → Afterglow** and step left or right to compare styles on
the same 12:34 sample. You can keep any style for every event. **Pinpoints**
marks each lit cell with a small dot. **Embers** adds softly pulsing halos.
**Ghost digits** shades the full squares. **Constellations** alternates fine
points with twinkling diamonds. **Off** leaves the usual dark guides and
blinking colon.

![Pinpoints, Embers, Ghost digits and Constellations during the same Falling event](screenshots/clock/afterglow.png)

To compare them in motion, pause Clock and choose **Events → Falling**.
Once the digits drop, pause again and open **Settings → Look → Afterglow**.
Changing the style keeps the pieces in place until you resume. The launcher
saves its choice when you start Clock.

Pause menu:

| Page | 800×480 | 1024×768 | 480×800 |
| --- | --- | --- | --- |
| Top | ![The top page, Look and Events with their summaries and Events selected, at 800 by 480](screenshots/clock/pages-800x480-top.png) | ![The top page, Look and Events with their summaries and Events selected, at 1024 by 768](screenshots/clock/pages-1024x768-top.png) | ![The top page, Look and Events with their summaries and Events selected, at 480 by 800](screenshots/clock/pages-480x800-top.png) |
| Look | ![The Look page, Theme Christmas selected and what Auto does under the rows, at 800 by 480](screenshots/clock/pages-800x480-look.png) | ![The Look page, Theme Christmas selected and what Auto does under the rows, at 1024 by 768](screenshots/clock/pages-1024x768-look.png) | ![The Look page, Theme Christmas selected and what Auto does under the rows, at 480 by 800](screenshots/clock/pages-480x800-look.png) |
| Events | ![The Events page from How often, Cell Swap selected with its Play lit and Coins Off, at 800 by 480](screenshots/clock/pages-800x480-events.png) | ![The Events page from How often, Cell Swap selected with its Play lit and Coins Off, at 1024 by 768](screenshots/clock/pages-1024x768-events.png) | ![The Events page from How often, Cell Swap selected with its Play lit and Coins Off, at 480 by 800](screenshots/clock/pages-480x800-events.png) |

Scenario Settings:

| Page | 800×480 | 1024×768 | 480×800 |
| --- | --- | --- | --- |
| Top | ![The launcher's top page, Look and Events with their summaries, then Renderer, selected, and Raster Scale, at 800 by 480](screenshots/clock/pages-800x480-launcher-top.png) | ![The launcher's top page, Look and Events with their summaries, then Renderer, selected, and Raster Scale, at 1024 by 768](screenshots/clock/pages-1024x768-launcher-top.png) | ![The launcher's top page, Look and Events with their summaries, then Renderer, selected, and Raster Scale, at 480 by 800](screenshots/clock/pages-480x800-launcher-top.png) |
| Look | ![The launcher's Look page, Theme Christmas selected and what Auto does under the rows, at 800 by 480](screenshots/clock/pages-800x480-launcher-look.png) | ![The launcher's Look page, Theme Christmas selected and what Auto does under the rows, at 1024 by 768](screenshots/clock/pages-1024x768-launcher-look.png) | ![The launcher's Look page, Theme Christmas selected and what Auto does under the rows, at 480 by 800](screenshots/clock/pages-480x800-launcher-look.png) |
| Events | ![The launcher's Events page from How often, Cell Swap selected and Coins Off, with no Play, at 800 by 480](screenshots/clock/pages-800x480-launcher-events.png) | ![The launcher's Events page from How often, Cell Swap selected and Coins Off, with no Play, at 1024 by 768](screenshots/clock/pages-1024x768-launcher-events.png) | ![The launcher's Events page from How often, Cell Swap selected and Coins Off, with no Play, at 480 by 800](screenshots/clock/pages-480x800-launcher-events.png) |

Up and Down move between rows, skip the headings, and wrap around through Back.
Left and Right change the focused row's value: a switch flips and a choice
steps. Right also opens a page's row. In the pause menu, A or Enter plays an
event's row, whose **Play** is lit while the row is focused. On a page's row A
or Enter opens the page, on any other setting it steps forward, and on Back it
goes back. A tap on a row's ‹, › or switch changes it, a tap on Play plays it,
and a tap on a page's row opens the page. B/Esc goes up one page: from the top
page of Settings to the pause menu's first page, and from the top page of
Scenario Settings out of them. C/F1 shows the controls help over the pause
menu; from Scenario Settings it shows the launcher's Controls. Start resumes
the Clock, or starts it from Scenario Settings. The pause menu opens on its
first page each time, and its Settings reopen where they were left, even after
Restart, until Back leaves them; each launch of the Clock starts them on their
top page. Scenario Settings start on their top page each time the launcher
shows or its scenario changes.
Holding Left or Right never repeats on these pages.

The control API calls the first page of the Clock's pause menu `pause.main`, as
it calls every scenario's pause menu, and the page holds `pause.resume`,
`pause.play`, `pause.invite`, `pause.events`, `pause.clock` (Settings) and
`pause.more`. Play as is the screen `pause.play`, with
`pause.play.seat.previous` and `.next`, `pause.play.duck`, `pause.play.stop`
while the seat plays, and `pause.play.back`. Invite is `pause.invite`, with
`pause.invite.<event>` for each visitor, and Events is `pause.events`, with
`pause.events.<event>` for each other event; each ends in `.back`. A choice's
control carries what its row says, such as `Invite` or `Busy`, as its value.
More is `pause.more`, with
`pause.controls`, `pause.restart`, `pause.return-to-launcher`, `pause.sound`
and `pause.more.back`, the names those controls have in every scenario's pause
menu. The settings pages' screens are `pause.clock` (the top page),
`pause.clock-events` and `pause.clock-look` in the pause menu, and
`launcher.settings` (the top page), `launcher.clock-events` and
`launcher.clock-look` in Scenario Settings. The font pickers stay
`pause.clock-fonts` and `launcher.clock-fonts`. `pause.clock.events` and
`pause.clock.look` open the pages, as `launcher.settings.clock.events` and
`launcher.settings.clock.look` do. A switch is `pause.clock.<setting>` or
`launcher.settings.clock.<setting>`, a choice adds `.previous` and `.next`, an
event's Play is `pause.clock.<event>.play`, and `pause.clock.back` or
`launcher.settings.back` goes back. Renderer, Raster Scale and Start Game keep
the names they have in every scenario's settings:
`launcher.settings.renderer.previous` and `.next`,
`launcher.settings.raster-scale.previous` and `.next`, and
`launcher.settings.start`.

Scenario Settings keep their changes on the pages until the Clock starts, which
saves them. Changes in the pause menu apply at the next host tick, even while
paused, and are saved for restart/relaunch. A save failure is shown on the page; settings then remain
active for the current session. Setting changes do not interrupt the current
animation or reset its physics, event ID, or cooldown. A format change during a
fall takes effect as the digits reform.

Press an event's **Play** to replace any active event or cooldown with a clean
preview, even if that event or automatic events are Off. This releases previous
physics/appearance resources, preserves the scenario instance and monotonic
event IDs, synchronizes the latest time, and resumes. It is deliberately
different from the strict, non-replacing `clock trigger`.

These are ordinary guarded UI controls, also available to CLI automation.
`gameplay.clock-controls` pauses the Clock and opens its pause menu, as C/F1
does; it isn't a button on the clock face:

```sh
spacewars-cli ui activate gameplay.clock-controls --expect-screen gameplay
spacewars-cli ui wait --screen pause.main --scenario clock --timeout 3s
spacewars-cli ui activate pause.clock --expect-screen pause.main
spacewars-cli ui state --json
spacewars-cli ui activate pause.clock.events --expect-screen pause.clock
spacewars-cli ui activate pause.clock.event-profile.next --expect-screen pause.clock-events
spacewars-cli ui activate pause.clock.falling.play --expect-screen pause.clock-events
spacewars-cli ui wait --screen gameplay --scenario clock --timeout 3s
```

Invite the crow, and wait for play to resume:

```sh
spacewars-cli host pause --timeout 3s
spacewars-cli ui activate pause.invite --expect-screen pause.main
spacewars-cli ui activate pause.invite.crow --expect-screen pause.invite
spacewars-cli ui wait --screen gameplay --scenario clock --timeout 3s
```

Settings reopen where they were left, so a second pass in the same run finds
`pause.clock-events` after `pause.clock`; `pause.clock.back` returns to their
top page, and from there to the first page. To leave the Clock, `pause.more`
opens More, and `pause.return-to-launcher` there returns to the launcher:

```sh
spacewars-cli host pause --timeout 3s
spacewars-cli ui activate pause.more --expect-screen pause.main
spacewars-cli ui activate pause.return-to-launcher --expect-screen pause.more
spacewars-cli ui wait --screen launcher.main --timeout 15s
```

Before a run, the launcher's pages take the same steps:

```sh
spacewars-cli ui activate launcher.settings --expect-screen launcher.main
spacewars-cli ui activate launcher.settings.clock.events --expect-screen launcher.settings
spacewars-cli ui activate launcher.settings.clock.rain.next --expect-screen launcher.clock-events
spacewars-cli ui activate launcher.settings.start --expect-screen launcher.clock-events
```

Use the current UI revision as `--expect-revision` for guarded scripts. Setting
changes acknowledge a queued operation; controls are temporarily disabled until
applied. Wait for a newer UI revision with enabled controls before another
mutation. Animation ticks still do not invalidate UI revision guards.

The face reforms using the **latest** reading, even across minute/hour changes
or a host-time correction. Resizing during an event restores the current face
and enters cooldown. Restart/relaunch starts a fresh seeded schedule. Standalone
Falling releases Rapier at reformation; automatic Duck releases it on exit/reset:
at most 28 moving bars plus two AM/PM letters and four arena bodies, with
123 colliders for Falling (32 bodies / 100 colliders without AM/PM),
or eight bodies/colliders at the Duck course ceiling, with no accumulating debris.
Player visits keep the run's arena across compatible events, with shared Falling/Meltdown
resource/lifetime bounds described above. Residents keep it for the whole run;
[Sharing the run's physics arena](#sharing-the-runs-physics-arena) gives its
bounds.

## Extending the event system

The face owns the latest time, stable segment identities, layout, and normal
appearance. `EventSchedule` owns only cadence, eligibility, selection, and
cooldowns. The typed `ActiveEvent` enum delegates to event-local implementations
in `scenarios/clock/src/events/`; each owns its phase and temporary resources.
Animation randomness uses a separate per-event seed, never the schedule's RNG.

The catalog declares each event's trigger (`periodic` or `time-change`), affected area and timing. Add a kind, its
setting, catalog entry, and an enum implementation when adding an event; keep
shared lifecycle tests and add event-specific tests. The setting goes in the
client's Clock settings table, `crates/engine-client/src/clock_settings_table.rs`,
under the kind's name, which is also its control's name in both settings menus.
The table says once what the setting's values are (Off and On, or Off and a
choice, as Rain, Crow and Marquee have) and how it changes `ClockSettings`.
Both menus build their pages' rows from the table, in `clock_menu.rs`, so the
setting appears on its page in each, in its section, with its controls, focus
and moves, and an event's row gets its Play in the pause menu, with nothing
else to change. A test checks that each menu offers every setting in the table
once. Finishing or
resizing drops the active event and restores the latest face and base palette;
residents of the run's physics arena stay through a resize, as below.
Restart/relaunch constructs a fresh scenario. There is no plugin framework and
no concurrent scheduler events: affected-area metadata does not permit overlap.
Marquee composes presentation passes *inside* one event; it does not opt out of
the shared scheduling or cleanup rules.

### Returning digit cells to their places

Several events take the reading apart, and every one of them has to put it back
by moving matter. A step where the cells vanish and re-materialize in place reads
as a glitch rather than an animation, however short it is.
`events/explosion/reassembly.rs` is the reference implementation, and states the
rules in its own comments:

- A cell travels from where it actually is to where it belongs. It never appears
  at the goal.
- A surplus cell joins a neighbour and shrinks, rather than fading out.
- A shortfall splits a new cell from existing debris and grows it from zero size.
- A reading that changes mid-animation retargets without restarting trajectories,
  so a colon blink or a new second does not jerk the whole face.
- The dim anchors are the substrate. They stay put while the lit cells move.

`SegmentRepresentation::Reforming` carries the rule in the type. Its payload is a
`Reformation` whose fields are private and which only
`SegmentState::begin_reforming` can build, from the segment's actual position,
angle and the lit cells it came apart with. No later reading changes those
cells, so a second ticking over during the return cannot redraw what is coming
home. There is no way to describe a segment as reforming at its own anchor
having never been lit, which is precisely the case that renders as a reading
appearing at the goal out of nothing.

A reading's light-blocking geometry is the reading. `render::plant_face_polygons`
and the visible frame both go through `render_marquee_face`, so a digit carried
off stops shading the plants it used to stand over, and one part way across
shades what it is actually over.

Conformance, measured rather than read:

| Event | How the reading returns | Standard |
| --- | --- | --- |
| Exploding digits | Flights easing position, angle and size together, retargeting in flight | Reference |
| Falling digits | Reforms from each segment's real landing pose, cross-fading the old shape into the new | Met |
| Cell swaps | Per-cell quadratic bezier with opposing bow; the 15-tick fade only corrects a reading that changed mid-swap | Met |
| Digit Slide | The old glyph slides out and the new one slides in, clipped per cell | Met |
| Slot Machine | Every reel opens on the glyph the face was showing and turns, clipped to its own slot, onto a whole stop; nothing is faded on | Met |
| Coins | Explosion's flights, with the pieces squaring up from discs into cells over the return; a coin the drain took comes home from just below the view, and each coin the magpie kept is grown back from the nearest coin that remains, by the shortfall rule | Met |
| Meltdown | Cells liquefy on real floor contact, and the face refills bottom-up and row-staggered as the puddle drains | Met by refill |
| Aquarium | The face stays anchored and solid throughout; nothing comes apart | Not applicable |
| Marquee, clock recipes | The reading dissolves into its own animation, which opens on the anchored pose | Met |
| Marquee, text recipes | The reading is carried clear of the frame and brought back the same way | Met |

Meltdown is the one sanctioned departure, and it is worth being exact about why.
Its cells do not travel home: each one grows upward from its own bottom edge at
its final position, row by row. What travels is the matter, through the water -
a cell becomes liquid on real contact with the panel top, its area is ledgered
into the pool, and the pool is reclaimed over exactly the ticks the face refills
in. A digit climbing back out of a draining puddle reads as the melt running
backwards, which is what the event is about. Any new event wanting this
treatment owes the same thing: a physical account of where the matter went and a
return coupled to it, not an alpha ramp standing in for one.

The measurements behind that table, at a 800x480 face with seed 7. Meltdown's
solid cells are all gone by tick 309, which is 603 ticks before the reform starts
at 912, so none is ever discarded on screen when the reform begins; across the
195 reform ticks the reading's ink, in whole cells, climbs from 2.00 to 90.00
while the puddle drains from 83 parcels to none, and the ink is 90.00 on both the
last reform tick and the first anchored tick, so the hand back is seamless. The
marquee used to drop the reading's ink from 95.40 to 0.00 by tick 45 with its
geometry never moving at all, and Clock spin and Digit spin compounded that by
drawing their copy at a rotation-fitted scale that landed on none of the face's
88 lit cells and on one of them respectively. All four clock recipes now open on
88 of 88 cells with a cell side equal to the face's own 18.77 px. Through a clock
recipe's handover the two copies of the reading sum to the face's full ink: Clock
wave and Clock spin hold 90.00 of 90 for the whole visit, while Clock chase and
Digit spin floor at 49.93 and 48.26, which is their own chase and sweep patterns
dimming cells to half rather than anything being put out.
`render::face_handover_contract` holds all of this, with the floor set at 45% of
the face's ink.

### Following the digits: surfaces

A resident that stands on a digit, such as a crow, a snail or a patch of moss,
has to ride whatever the digit does. `scenarios/clock/src/digit_surfaces.rs`
publishes each lit digit cell as a *surface* it can attach to, and its module
comment states the contract. The colon only blinks in place and the AM/PM
pixels are too small to carry anything, so neither is a surface.

- **Identity.** A surface's id is the serial it was admitted with, which a run
  never reuses. A restart is a new run and starts again from 1. Where a surface
  was admitted (its slot and cell) is provenance, not identity: a swapped cell
  keeps its id at its new place, and a replaced glyph's cells are new surfaces
  even where they overlap the old ones.
- **Frame.** `origin`, `angle` and `scale` map a local point in grid units to
  the world, so a local point survives a resize. The `footprint` is the
  supporting rectangle in the surface's own frame, a lit cell's being
  0.4 grid units either side of its centre. A footprint that shrinks off a
  local point drops that attachment, while the surface goes on.
- **Lifecycle.** A surface is admitted once, handed off between geometry
  sources any number of times, departs at most once and is retired once, with
  a reason. A *departing* surface carries what is on it until it is retired
  but takes nothing new. Nothing comes back from departing or retired.
- **Presentation.** `opacity` and `clip` say how a surface is drawn, not
  whether it exists. A surface can be invisible and still carry things, and
  surfaces sharing one drawn cell sum to its ink.

| Source | What moves the surface |
| --- | --- |
| `anchored` | At rest on its place in the face |
| `slide` | Digit Slide's slide through its slot |
| `rigid` | A rigid body in the event's world, named by `body` |
| `ballistic` | Standalone Meltdown's ballistic step |
| `return` | An authored path home after physical motion |
| `refill` | Meltdown's refill, growing each new cell upward |
| `swap` | Cell Swap's exchange paths and its correcting fade |
| `reel` | A Slot Machine reel |
| `marquee` | A Marquee carrying the face with its own transform |

| Retirement | Why |
| --- | --- |
| `replaced` | Its glyph gave way to another: a new reading, font or format, or the glyph an event brings in |
| `interrupted` | The event moving it ended early, away from its place |
| `merged-away` | A surplus Explosion block shrank into its neighbour |
| `melted` | Melted on contact with the floor |
| `exited` | Left the view as a solid |
| `reclaimed` | Solid material Meltdown reclaimed when the face refilled |

What each event does with the face's surfaces:

| Event | Surfaces |
| --- | --- |
| Face at rest | One per lit cell. Seconds, the colon, colour and a resize keep every id. A changed glyph, from a reading, font or format, is replaced |
| Digit Slide | A changed slot's old glyph, or every slot's in a preview, slides out departing, and each cell is retired once it is clipped out. The new glyph is admitted sliding in and handed back at the end. Unchanged slots keep their ids |
| Falling | Each cell rides its segment's body, then returns. Cells the new reading still lights come home as themselves, the rest fade out departing and new ones fade in |
| Exploding digits | Blocks carry the cells' surfaces through the burst and the flight home. A surplus block departs and is merged away when it has shrunk to nothing. A block split off the debris is a new surface that grows from zero |
| Coins | As Exploding digits: the pieces carry the surfaces out and home. A round piece's footprint is the square inside its disc, and a turning piece's is as wide as it is drawn |
| Meltdown | Solid blocks carry their surfaces until they melt, leave the view or are reclaimed. The refill is a new face that grows upward. Water is never a surface |
| Tanks | A cell a shell knocks loose carries its surface on its block. A damaged digit's cells, loose or still standing, come home with their surfaces by Exploding digits' return |
| Marquee, clock recipes | The face's surfaces ride the recipe's transform, at the opacity the recipe draws. The fading anchored copy is presentation and owns nothing |
| Marquee, text recipes | The face's surfaces are carried clear of the frame and brought back as themselves |
| Cell Swap | Each surface rides its exchange to the cell it lands on. A reading that changes fades surfaces out and new ones in |
| Slot Machine | The opening glyph rides its reel out departing. Each reel's landing digit is admitted when it comes into the window. The numbers between them carry no surfaces |
| Color Cycle, Rain, Aquarium, visitors | The face stays anchored |

An event cut short, by a preview, a resize or anything else that ends it
early, never snaps a piece home. A departing piece is retired for its own
reason wherever it is. Of the rest, a piece resting at its own cell is handed
back, which includes every piece of an event that has not moved yet, and a
piece away from it is retired `interrupted`. A Marquee that has moved the face
retires it `interrupted`; Clock chase, which never moves it, hands it back.

`ClockState::digit_surfaces` publishes every surface after each step, in a
fixed order: the slots no event holds, then the active event's pieces.
Publication is a read of the state that also draws the face, so a published
pose is where the cell is drawn. Clock makes it once, at the end of each step
or resize. The ledger finds that step's hand-offs and departures in it, and
`digit_surfaces` and the control state serve it until the next. A reading or
setting applied while paused arrives in a step that does not tick, and is
published like any other. `surface_changes` keeps the last 1,296 lifecycle
changes, numbered in sequence. That is a convenience, not a bound on a step: a
step that ends an event and changes the reading, font and format at once
records several changes for some surfaces. A consumer that finds a gap has
missed some, and catches up from the publication: a surface it holds that is no
longer published has been retired. At most 648 surfaces are alive at once, an
outgoing and an incoming glyph in every slot with room for a retargeted
cross-fade. The events keep within that by construction, and debug builds and
the tests check it.

Clock's control state reports them as `digit_surfaces`, from schema 22. Its
`accounting` gives the surfaces `live` and `departing` now, `peak_live`, and
over the run those `admitted`, `handed_off`, `departed` and `retired` by reason,
with the last change's `sequence`. `sources` counts the live surfaces each source
is moving. `sample` holds the lowest id in each slot for each source, departing
or not, with its pose in world mill units, at most 16 of them. `recent` holds
the latest 16 changes. `limits` gives those bounds. Text `clock state` prints
the counts, the run, the sample and the latest changes.

`digit_surface_tests.rs` holds the contract. Every check reads the rendered
frame, so a pose the face does not actually draw fails. A marker fixture stands
in for a resident: it attaches a local point to a surface and follows only what
the contract publishes. The sweep runs every event at every layout, through all
four fonts, resizes part way through each and before each moves, changes the
reading, format and font while paused, and replays events cut short by each
other, repeated and paused. It checks that each surface lives one lifecycle and
that the same inputs record the same one.

### Sharing the run's physics arena

Rigid bodies that meet a visiting duck, or outlive the event that made them,
live in the run's one arena: `ClockArena` in `scenarios/clock/src/arena.rs`.
Its module comment states the rules, and `arena_contract.rs` holds them:

- **One world, one step.** There is at most one arena world, and every tick
  that moves time steps it exactly once, whoever holds it. A tick that does not
  move time steps nothing.
- **Owners claim it.** A visit claims it for its terrain and character, and
  one event at a time shares it beside a visit: Aquarium, Explosion, Coins,
  Falling or Meltdown. Falling also claims it beside a stranded spaceling
  while no visit holds it, for its bars and two walls of its own at the
  sides of the view. The spider claims it for its stay, with its body, its
  line, the frame it climbs and a proxy for each digit cell
  ([below](#the-spider-on-the-digits)). A crow visit claims it, with each
  crow's body and a perch on top of each exposed digit column, which its
  crows share ([above](#crow-visitor)). A spaceling a Tanks fight left stranded claims
  it for its stay, with its body and one perch
  ([above](#stranded-spaceling)). A visit to the chess board claims it for
  the board, one fixed body that stands on the floor, for the duck that
  carries it and for the crow that flies in to play
  ([above](#chess-board-405)). Residents keep it for the rest of the
  run, including retained soil and the [evergreen](#an-evergreen-on-the-left-bank). The first claim
  builds the world and the last to let go takes it away. Each owner's bodies
  take identities from its own ranges in `arena::ids::canonical`, and an owner
  that lets go takes only those. The world pulls at the world scale's
  18 m/s², and the solver's length unit stays at 1 m across handoffs and resizes.
- **Claims are bounded.** Each owner declares a budget of bodies, colliders
  and joints. Before any tree reservation the ordinary arena holds at most **289 bodies / 321 colliders** and one
  joint, the spider's line: a visit, the largest event, a crow visit, a
  stranded spaceling, a visit to the chess board, soil and one fixture together, so
  everything Clock ships fits. A crow visit's room is four crows' bodies and their 24 perches
  (#370).
  The spider takes no more room than the largest event, so beside a visit and
  the residents it fits where an event would, and it never shares the arena
  with an event that has bodies. The crow's room, and the floor kept under
  it, is reserved whether it is there or not, as soil's is, so it never takes
  room another claim counts on and only the duel refuses it. A stranded
  spaceling's two bodies are reserved the same way, and in the duel too,
  whose hills leave it behind and rise again while its beam lifts it out.
  The three bodies of a visit to the chess board are reserved as the crow's
  are, and the duel refuses that visit too.
  At most **9** owners hold it at once, and at most **4** of them are
  residents, soil included. A claim beyond those is refused before anything
  changes, as `residents` or `capacity`. So is a visit, an event, the spider
  or the crow that uses the floor while the residents do not fit the view, as
  `layout-incompatible`. The walls at the view's edges and the spider's frame
  hold everything in view but the birds, so they come and go over it.
  Each crow of a visit is in a collision group of its own (`arena::crow`),
  the magpie and the birds at the chess board in the first crow's
  (`arena::BIRD`), and the frame (`arena::FRAME`) filters them all out.
  Debug builds audit every step: each body belongs to exactly one owner
  holding the arena, or to the floor kept under whoever rests on it, and no
  owner exceeds its budget, joints included.
- **Residents rest on real support.** Soil is fixed in place. A fixture's
  balls rest on a visit's terrain while the visit holds the arena, on an
  event's own floor, or otherwise on the floor the arena keeps under them,
  closed or open at the drain. They are never pinned to support that has gone,
  and they leave the arena only by falling out of the view.
- **A resize keeps residents.** It still finishes visits and events, but the
  residents stay in the same world. A resting ball beyond a narrower view comes
  in just far enough to lie within it, keeping its height and motion
  (`clamped`). Balls that could only come in by landing in each other or in the
  floor stay where they are, with the floor they stood on (`declined`), and the
  arena takes nothing that uses the floor until a resize they fit, or their
  leaving.
- **The run ends once.** Restart and leaving Clock each drop every world the
  run held, exactly once, and the next run starts with no residents, claims or
  world. Nothing of a run is kept on disk, so an application restart starts
  clean too.

An event that needs rigid bodies in the shared world declares an `Owner` with
its identity ranges and budget, asks `arena::admits` before it changes
anything, claims the arena rather than building a world of its own, and lets
go of only its own claim. If its budget raises `ARENA_CAPACITY`, record the new
caps here. Falling's walls do not: its batch and walls take 32 bodies and
241 colliders, within Coins' 240 bodies and Aquarium's 243 colliders.
Beside a stranded spaceling and the crow, the two fixture owners
`SPACEWARS_CLOCK_ARENA_FIXTURE=two-owners` starts still leave them room; a
third would not.
Standalone Falling, Explosion and Coins still step worlds of their own, so
their bodies meet residents only once a player joins and the arena adopts that
world. With a tree present, Falling moves its loose pieces into the tree's
world to preserve the joints and their accumulated damage. When Falling
begins beside a stranded spaceling its bars fall in the arena and meet
the residents.
Clock's state publishes all of this in its
[`arena` object](#public-controls-and-synchronized-captures) and each event's
`blocked_by_arena`, and `clock trigger` fails an event the arena would refuse
with `action-unavailable` and the arena's notice.

To see residents in the real client, start Clock with the development arena
fixture. `SPACEWARS_CLOCK_ARENA_FIXTURE=default` drops the ordinary fixture's
three balls onto the floor, and `two-owners` adds a second owner with two balls
near the walls, where every visit's course has ground. Any other value, as in
ordinary Clock, starts none. The balls are drawn pale, like the wood they rest
on.

Start the client with the switch and choose Clock in the launcher, so that the
run starts in the window's own view. A direct `--scenario clock` start can build
the run before the window has a size, in the default 1280×720 view. A 1024×768
window then brings the outer balls in (`clamped`), but a near-square or portrait
window is narrower than the fixtures fit: the arena declines them as after any
such resize, and `clock state` shows `layout incompatible=true`.

```sh
SPACEWARS_CLOCK_ARENA_FIXTURE=two-owners cargo run --release -p engine-client
# Choose Clock in the launcher and start it, then:
spacewars-cli clock state
spacewars-cli clock trigger duck
spacewars-cli clock trigger meltdown
spacewars-cli clock events
```

At rest, the two owners hold the arena with all five balls asleep on the closed
floor (timings vary by machine):

```text
Arena: 2 claims, 2 residents (at most 9 and 4); 6 bodies, 6 colliders, 0 joints (at most 289, 321, 1); floor 1 bodies
Arena claims: fixture 0 3/4 bodies, 3/4 colliders; fixture 1 2/4 bodies, 2/4 colliders
Arena run: 1 worlds, 183 steps; granted=2 released=0 refused=0; layout incompatible=false, last remap=None
Arena step: 3 us (collision detection 2 us, solver 0 us); bodies active=0 sleeping=5; pairs candidate=5 contact=5, contacts=5, CCD substeps=1
```

The duck's visit joins their world as a third claim, and its course takes the
place of the floor the arena kept. Beside it the two owners leave no room for
Meltdown, so `clock trigger meltdown` fails with `action-unavailable: The arena
has no room for this`, and `clock events` shows `blocked by arena=capacity` for
Meltdown, Explosion, Coins and Aquarium:

```text
Arena: 3 claims, 2 residents (at most 9 and 4); 10 bodies, 10 colliders, 0 joints (at most 289, 321, 1); floor 0 bodies
Arena claims: fixture 0 3/4 bodies, 3/4 colliders; fixture 1 2/4 bodies, 2/4 colliders; visit 5/11 bodies, 5/11 colliders
```

The PR smoke workflow
`clock::arena_residents_share_a_visit_refuse_what_has_no_room_and_end_with_the_run`
runs the same sequence under Xvfb. It then restarts mid-visit and starts again
from the launcher, each time finding the fixtures alone in a fresh world.
`client_scenarios::clock::arena_tests` draws a settled two-owner run through
both render adapters; set `SPACEWARS_CLOCK_ARTIFACTS=DIR` to keep its PNG and
SVG captures. The `residents`
[benchmark fixture](clock-performance-lab.md#fixed-workload-benchmarks) is idle
Clock with the same two owners, and measures what residents cost at rest;
[Idle arena residents](clock-performance-lab.md#idle-arena-residents-2026-10-31)
records it.

Known limits:

- An automatic visit's duck can push a resting ball out through its door. The
  ball then leaves the arena like any other fall.
- A floor that closes at once, as Rain's panels do when Rain finishes part-way
  open, can appear under a resident resting below its surface, and the solver
  lifts the resident out.
- A declined resize lasts until a resize the residents fit, or until they leave.
- Standalone Falling, Explosion and Coins meet residents only after a player joins.
- While an event simulates apart from the arena (standalone Falling,
  Explosion, Coins, Meltdown or Aquarium, or Rain's floats), the floor plants,
  ceiling light and soil delivery query that event's world if it has one.
  A fixture's balls neither crush plants nor block light or soil meanwhile.
  Soil has its own checks. The evergreen samples its own arena and the floor
  plants' shade. Its foliage continues to shade the floor plants too.

### Growing an evergreen

Open Clock and choose **Events → Evergreen**. Watch both banks. One to
three conifers take root a second apart. Snow starts ten seconds after
the first seed. The trees stay when it melts, along with any broken
branches. The next storm falls on the same trees.

| One second | Five seconds | Ten seconds |
| --- | --- | --- |
| ![First shoots](screenshots/clock/grow-picade-60.png) | ![Three saplings growing at different rates](screenshots/clock/grow-picade-300.png) | ![The grove before the first snow](screenshots/clock/grow-picade-600.png) |

| Snow settling | After drainage |
| --- | --- |
| ![Snow on branches and digits](screenshots/clock/grow-picade-1679.png) | ![The grove back on level ground](screenshots/clock/grow-picade-3000.png) |

**Christmas lights.** Choose **Pause → Settings → Look → Theme → Christmas** to
see them now, or leave **Auto** on for December nights. At 18:00 the
lights fade in with the face. They stay steady until the fade at 06:00.
Changing the theme leaves the same trees in place.

Small gold lights appear in staggered rows as the boughs grow. When a
needle fan crowns the tip, it gets a light of its own. Each bulb moves
with its fan as the wood bends. Snow can hide it until the thaw. If a
branch snaps, all the lights beyond the break go out together, even
while the needles are still green. New shoots can light up as the tree
regrows. The warm glow adds no heat, weight or light for growth.

| First snow at 21:34 on Christmas Eve | Snow settling on the same trees |
| --- | --- |
| ![Warm lights in three conifers below the face](screenshots/clock/theme-800x480-grove-600.png) | ![Snow covering some of the lights on the boughs](screenshots/clock/theme-800x480-grove-1679.png) |

With Clock open, the CLI can follow the first event from planting to snowfall.

```sh
spacewars-cli clock trigger evergreen
spacewars-cli clock wait --event evergreen --phase growing --min-phase-tick 60 --timeout 5s
spacewars-cli clock wait --event evergreen --phase snowing --timeout 15s
spacewars-cli clock state --json
```

**Placement.** The event seed picks a first bank and a count. The
first seed needs a level site with room for a crown 14 m across and
16 m high. If neither bank fits, Clock leaves the scene alone. On a
roomy floor a second seed goes near the other edge, 2 m farther in
on the left or 4 m on the right to leave the duck an entrance. The left
crown stays close to its lamp. The third seed goes near the gap between
the minute digits. Their changing shadows let light reach it through
the morning, when the leading zero can shade one spot for hours.
Shallow rooms like 16:9 have space for two tips in the gaps between
digits. Clock checks the ground again as each seed comes due. A visitor
can block a later seed without disturbing the trees already growing.

The grove takes one resident slot. Events that need the whole floor
clear, including Tanks, remain unavailable while it occupies the bank.
Switch Evergreen off under **Settings → Events** to keep it out of future
automatic selections. A restart clears the grove.

**Growth.** Evergreen is periodic event 18. The first visit holds one
event slot through 10 seconds of `growing` and the 40 seconds of
[Snow](#snow-on-the-digits-and-evergreen). Its automatic reuse delay is
45 seconds. During establishment each seed gets full light and its roots
have full water and nutrient availability where they touch soil. Garden
Lab's conifer policy decides where to grow. Each tree pays for its own
tissue. The arena steps once per frame for the whole grove. Grass and
moss keep their ordinary pace and light.

| Planting | Starts at | Plant steps per second | Age when snow starts |
| --- | --- | --- | --- |
| First | 0 s | 32 | 320 |
| Second | 1 s | 28 | 252 |
| Third | 2 s | 24 | 192 |

As the snow starts, all the trees join the six-second plant timer.
Each samples the room's light through the same snapshot of the digits,
wood, grass and needles before any tree grows. Each root ball draws on
the soil supply. Pausing stops both clocks. Interrupting growth leaves
each sapling at its current age and cancels any unplanted seeds.
Evergreen and Snow start directly with snowfall while any tree remains,
even if only dead wood is left. Neither repairs the trees or tops up
their reserves.

**Inspecting the grove.** The CLI lists the trees in planting order.
In JSON, `arena.evergreen` is the first remaining tree. If there are
more, `arena.additional_evergreens` lists them. Use `body` to follow
a tree as other trees leave. The organism and tissue numbers are local
to each tree. Each tree's [`recovery`](#needles-on-replacement-branches)
counts last for its stay in the room. The counters in `snow` cover the
whole grove. They start at zero and stay there through growth.

**A day with the grove.** The day and repeated-snow checks below
predate the [fix for shed branches](#when-a-tree-sheds-a-branch).
A workstation check started a storm at 12:34
with seeds 42 and 43 on each of the four layouts below. Four more runs
used seeds 7, 13, 19 and 25 on the 5:3 layout to check the left entrance.
The 34 trees kept 1,654 of their 1,802 living wood segments attached
through the storms. No joints broke during the last two seconds of
cleanup or the two seconds that followed.

After the storm the check advanced the reading once per minute, with
ten biology steps and ten physics steps per minute, through the next
12:34. All 34 trees still had living wood and needles. This tests a day
of light and growth with less time for motion than on the shelf.
On the 5:3 layout with seed 13 the second tree went from 54 attached
wood segments to 33 during the storm and grew back to 45 by evening.
Later break counts were sensitive to playback speed. From 07:30 to
12:34 that tree had 12 more breaks. Replaying those hours with 12
physics steps per plant step gave six more breaks. Both runs ended
with 46 living wood segments attached and 14 living needle clusters.

**Repeated snow.** With other events off, a second check grew the grove at
12:34 and sent snow every 4 hours 48 minutes, five storms per day including
the first. Each storm minute ran all 3,600 physics steps. Between storms
the reading advanced once a minute with ten plant steps and ten physics
steps per minute. These are accelerated runs. They give the trees less
time to sway between storms than they have on the shelf.

All 17 trees in six four-day runs kept roots, living wood and needles.
The counts below include new growth and exclude detached branches. The
first four runs used seed 42.

| Layout | Trees | Living wood before snow | Living wood after 20 storms | Needle clusters after 20 storms |
| --- | ---: | ---: | ---: | ---: |
| 4:3 | 3 | 157 | 141 | 119 |
| 5:3 | 3 | 158 | 138 | 113 |
| 16:9 | 2 | 108 | 100 | 81 |
| 3:5 | 3 | 162 | 137 | 111 |
| 5:3, seed 43 | 3 | 158 | 139 | 115 |
| 5:3, four physics steps per plant step between storms | 3 | 158 | 143 | 120 |

With just the first storm, the 5:3 grove on seed 42 ended day four
with 156 living wood segments. More time for motion between storms
also mattered. The youngest tree broke 15 joints at one physics step
per plant step and three at four steps.

Two longer runs repeated the 5:3 and 3:5 trials with seed 42 for
12 days at one physics step per plant step between storms. All six
trees still had live roots, wood and needles after 60 storms. The
5:3 grove ended with 138 living wood segments and 113 needle clusters.
The portrait grove had 136 and 109.

The portrait run showed how much regrowth a count of living wood
can hide. The left tree had 46 living segments before
storm 50, 44 just after it and 48 within the next hour. By storm 53
it had 45. Over that stretch 13 joints broke, several between storms,
and the tree grew 22 new wood segments. Its lifetime count rose from
63 to 85 of the 96 allowed.

On day 12, three hours after the start of storm 56, the first sample
at the limit showed 45 living wood segments and 34 needle clusters.
There were 89 pieces of wood still in the room and seven that had
left it. All 96 count against the allowance in
[`Evergreen::develop`](../scenarios/clock/src/evergreen/biology.rs).
That tree can keep living, but it cannot grow another wood segment.

#### When a tree sheds a branch

When a hinge breaks under load, the limb can live on its share of the
stores for a while. When the tree sheds a bough, it gives up the
tissue and its stores at once.
Clock now follows Garden Lab in releasing the hinge where the bough
met the tree. The rest of the bough falls together, with its mass and
motion intact. Shedding adds nothing to the mechanical break count.
The wood still counts toward the tree's lifetime limit of 96 segments.

Previously Clock freed the growth cells but left the bough hanging.
On the youngest 5:3 tree, a new tip grew on top of three old ones at
the same spot. The old pieces still had mass and cast shadows. Their
hinges could break long after the tree had given them up.

The first check replayed storms 50 and 51 on the original portrait
grove. The three runs below started from the same state at minute
14,112 and ran until just before storm 52 at minute 14,688. Only the
number of physics steps **between** storms varied. In all three runs
the left tree's first break came in the snow, on the same live bough.
Most of the extra breaks at the fastest playback involved wood that
had already left the plant.

| Physics steps per plant step | Live wood breaks | Breaks on discarded wood | Wood slots used by the end |
| ---: | ---: | ---: | ---: |
| 1 | 2 | 11 | 84 |
| 4 | 2 | 4 | 76 |
| 12 | 1 | 1 | 75 |

Two shorter replays gave the branches 60 and 360 physics steps per
plant step. The same bough broke in storm 50. In both runs, 24 minutes
after the storm began, a new tip grew right on top of a discarded one.
Even at 60 physics steps a second the old hinge still held.

Releasing the hinge was enough to stop the repeated breaks on the
youngest 5:3 tree. Over minutes 4,000 through 4,575 it went from
three, two and two broken hinges at the rates above to zero at all
three. At one site the tree shed a tip where a needle would have
received only 50 light units. When it tried again the needle got
1,000 units and grew.

#### How a branch decides to try again

The left portrait tree showed why that second chance can get expensive.
Releasing shed wood cleared the way for a new tip almost immediately.
With the original growth policy, the tree spent 30 of its 42 new wood
segments on the same tip, two cells right of the trunk at height 11.
All 30 fell. The wood site got enough light for growth, but the needle
would have grown one cell higher. Each time the tree gave up on the
tip, the upper cell received just 50 to 294 units. A needle needs 400.

The [shared conifer](plants.md#the-hand-written-conifer) now waits for
a light reading before extending a branch. At the last step it also
checks the future needle site. An intermediate segment can still cross
shade to reach a brighter spot. The tree still measures at most 64
empty cells per step, rotating through the sites when it needs more.

A passing shadow can still reach a new branch. In one replay the light
at the needle site fell from 874 to 203 between decisions. A healthy
tip at full reach now waits through [dim light across the crown](plants.md#rest-in-low-light)
while the tree has at least half of each reserve. In daylight a tip that
remains in local shade can still fall. Shading one side of the tree in
[Garden Lab](garden-lab.md) still cost it nine bare segments. It grew
no replacements in that shadow.

The following checks replayed the same portrait grove from planting
with seed 42. The tree began with 54 wood segments. Each storm minute
ran at 60 Hz, with one physics step per six-second plant step between
storms. Attempts count only the wood grown at the problem site.
The lifetime total covers the entire left tree.

| Rule after releasing shed branches | Attempts on day one | Wood slots used after 24 hours | Wood slots used after 30 hours |
| --- | ---: | ---: | ---: |
| Original growth policy | 30 | 96 | 96 |
| Check the future needle site | 11 | 84 | 96 |
| Also keep a healthy tip through dim light | 1 | 63 | 63 |

**Two hours at shelf speed.** At 19:04, 390 minutes after planting,
both versions had 52 living wood segments on the left tree and had
used 63 slots. From there the check ran the next two hours at 60
physics steps a second. The original growth policy grew 18 segments
and shed 24 across that tree. The revised tree kept all 52, grew no
new wood and shed none. Neither tree broke a hinge in those two hours.

**Four days with the revised conifer.** In accelerated runs with seed
42, all 11 trees kept living roots, wood and needles after 20 storms.
The lifetime totals below follow the trees in planting order.

| Layout | Living wood | Needle clusters | Wood slots used per tree |
| --- | ---: | ---: | --- |
| 4:3 | 144 | 122 | 54, 56, 55 |
| 5:3 | 141 | 114 | 66, 55, 56 |
| 16:9 | 100 | 81 | 56, 59 |
| 3:5 | 143 | 113 | 70, 74, 56 |

#### Needles on replacement branches

`spacewars-cli clock state` shows how many branches each tree has
replaced and how many of those grew needles. In JSON the first tree's
counts are in `arena.evergreen.recovery`. Each tree in
`arena.additional_evergreens` has its own `recovery` object.

- `started` counts a replacement when surviving wood grows a branch
  back into a cell where it had one before. A bough can grow back
  several segments in one attempt. Another cut and retry count again.
- `sprouted` counts replacements that grew at least one living needle
  fan on the new wood, including its outward growth.
- `matured` counts those that brought a fan to full size.

Each branch gets credit once at each stage. A fan on a regrown tip
counts toward the most recent cut on the path back to the trunk.
The counts exclude the initial crown, new growth into unused sites
and needles on fallen wood. A later loss leaves earlier milestones
in the totals. In the four-day checks above, 37 replacements started,
seven sprouted and one grew a full-size fan.

| Layout | Replacements started | Grew needles | Grew full-size needles |
| --- | ---: | ---: | ---: |
| 4:3 | 3 | 0 | 0 |
| 5:3 | 10 | 2 | 1 |
| 16:9 | 5 | 1 | 0 |
| 3:5 | 19 | 4 | 0 |

Light and reserves alone cannot guarantee new needles. In a full-light
check the established tree grew back the outer two segments of its
lowest right bough. At plant step 320 both were still bare. The trunk
had reached size 16 and was already supplying 96 units of foliage, the
most it could carry under the [shared tree rule](plants.md#growth-points-and-bids).
This limit is separate from Clock's lifetime allowance of 96 wood segments.

On the first day of the portrait run the left tree started four
replacements. All stayed bare. A check after each plant step found
no capacity for another needle in 98% of observations, counting each
attached replacement once per step. On the right tree four of five
replacements grew needles that day.

#### Snow loads and recovery

**Storm damage.** A single-tree comparison grew a fresh tree at 12:34 for
each of six seeds (1, 9, 13, 31, 42 and 4242) on each of four layouts
(4:3, 5:3, 16:9 and 3:5). Each run included two seconds after the floor
returned to level. One broken joint can take several pieces of wood with
it. Each tree started with 54 living wood segments.

| Snow and floor return | Mean broken joints per tree | Mean living wood still attached | Storms without a break |
| --- | --- | --- | --- |
| 320 kg clumps, linear cleanup | 5.88 | 69% | 2 of 24 |
| 160 kg clumps, gradual return | 0.79 | 96% | 14 of 24 |

Both showers averaged 254 clumps. With the heavier snow, 36 joints broke
as the event released the floor or in the next two seconds. With the
lighter snow and gradual return, the lip was within 0.4 mm of level one
frame before release and no joints broke during that interval.

**Light and regrowth.** A branch that snaps off lives on its reserves. Once all
its tissue dies, the shared Garden Lab rule frees the cells it grew in.
The fallen wood stays on the floor. The conifer can spend its own stores
to grow into the opening if the surviving tips have enough light and
support. A dead tree stays dead.

The lit strokes of the digits cast shade. With steady lamps at noon on
the 4:3 face, the same tree near the left corner received about twelve
times as much light at its needles as it did under the second hour digit.
Under the first hour digit it received nearly as much as in the corner.
These averages cover 18 minutes after cutting the same outer tip on each
tree. On the right bank the conifer replaced that tip after 19 minutes
of plant time. Under the second hour digit it had yet to replace it
after 90 minutes. The reading, lamp positions and shape of the crown
all affect which tips get enough light.

**First night.** Before the grove, a check with seed 9 grew one tree at 22:00
and ran the storm at normal speed. From then on the check advanced the
reading once per minute, with ten biology steps and ten physics steps
per minute through 07:30. It sampled the lighting and plant response over
the night, with less time for physical motion than on the shelf. The trees
on all four layouts had living wood at dawn and regained energy in daylight.
At dawn the tree had 44 living needle clusters on the 5:3 layout and all
47 on the other three. At 16:9 its stored energy rose from 2,130 to 4,381
units in the next hour.

### An evergreen on the left bank

Set `SPACEWARS_CLOCK_ARENA_FIXTURE=evergreen` when starting the client, then
open Clock. This is the placement fixture for
[#229](https://github.com/aortez/space-wars/issues/229). It starts with an
established tree on the left. Choose [Evergreen](#growing-an-evergreen)
on a fresh Clock without the fixture to see it grow from seed.

```sh
SPACEWARS_CLOCK_ARENA_FIXTURE=evergreen cargo run --release -p engine-client
# From a second terminal
spacewars-cli clock state --json
```

![The evergreen rooted in the bank beside the Clock face](screenshots/clock/evergreen-picade.png)

The same tree stands about 15 m above ground on the
[HyperPixel](screenshots/clock/evergreen-hyperpixel.png),
[wide](screenshots/clock/evergreen-wide.png) and
[portrait](screenshots/clock/evergreen-portrait.png) layouts. The pictures
show four seconds of motion with events off. The crown draws behind the lit
digits. On a shallow display it starts in the gap between the hours. Both adapters draw the boxes where the solver put them, with the
needles and cones carried by their branches.

**What the fixture imports.** Garden Lab grew the conifer from seed 42 to tick 600 in
full sun. Clock validates that saved organism through `Plants::admit`.
It starts with 28 woody roots, 54 wood segments, 36 shoots and one cone,
all alive. The sizes sum to 56 for roots, 183 for wood, 96 for shoots and
one for the cone. Its stored nutrients, water and energy start at
6,422, 6,326 and 6,326 units. `arena.evergreen` reports these imports
separately from the stores that remain and every unit spent on growth
since arrival. It also reports age in biological seconds, last intake,
living and retained tissue, anchors, breaks, fallen wood and immersion.
`ClockState::evergreen()` adds the tissue graph and each part's body ID,
pose, velocity, dimensions and mass.

**What holds it up.** The trunk starts at floor level. The roots occupy a
5 m wide, 7 m high volume of soil, 6.5 m below grade and 0.5 m above.
Its full mass of 56 tonnes, center of mass and inertia travel with the
bank. Clock models contact at the exposed half-meter of soil. That is
the part that can slide, tip or fall with a panel and displace water.
The buried portion supplies roots and holds their anchors without a
second collision surface inside the floor. Closing a drain adds no
anchor. Only roots still gripping the soil take up nutrients and water.
Set `SPACEWARS_CLOCK_GRASS_INSPECT=1` to see the buried roots in cutaway.
The two hosts use the same root grip, wood section, mass and drag in
`engine_rapier::tree`.

**What changes.** The same Clock timer advances the tree and the floor
plants once every six unpaused seconds, or 600 steps per hour. Garden Lab
keeps its own pace. Clock's reference experiments run at one step per
second and preview runs at 16 steps per second. A step always buys the
same amount of biological time. Changing speed keeps a partial step.
The tree and floor plants see each other's shade before either grows.

The conifer senses the plate's balance and each connection's load. Its
[low-light response](plants.md#rest-in-low-light) lets it draw on stored
energy overnight. The Clock test holds the settled tree still, advances
the reading minute by minute from 22:00 to 07:30, and runs ten plant
steps per minute. It checks both half-hour fades and all eight hours at
night output. All 36 original needle clusters survived in the four
layouts above. Each tree drew down its energy reserves overnight, then
refilled them and paid for growth. In the midday experiment at 12:34 a
second cone appeared and both cones ripened within 20 simulated minutes.

A real impact, a lost anchor or a long drought can still kill tissue.
Completely dead wood retains its hinges, mass and any surviving root
anchors. Broken branches keep their motion and their share of the stores.
The arena still steps once per moving frame. A pause advances neither timer.

**Limits.** The fixture uses a single tree. A second admission returns
`residents`, even after death. An occupied site returns `placement`.
The same arena claim covers the entire grove in the event. The trees
and their offcuts reserve 585 bodies, 585 colliders and 399 joints,
with up to 192 extra needle colliders during snow. The grove also
reserves a body and collider for each of the 216 digit cells. Only
cells still holding wood need their own square after the visitor
leaves. A resize translates the trees and fallen wood together.
A tree that falls entirely below the room leaves on its own. The last
one out releases the claim.

| Work | Limit per tree |
| --- | --- |
| Wood, including shed and detached segments | 96 bodies over the stay, with at most 96 hinges |
| Loose offcuts | One per segment and one extra block for a brace, up to 97 bodies without tissue |
| Joinery | One peg and one timber joint |
| Roots | 35 cells in the ball, at most 35 anchors |
| Shoots and cones together | 64, including retained foliage on shed wood |
| Tissue | 195 across all pieces, with the conifer policy's own 160 limit |
| Arena reservation | 195 bodies, 195 colliders and 133 joints |
| Light per biological second | 64 living needle tips and 64 candidate sites, in batches of up to 64 |
| Immersion per moving frame with water | One box query per solid, at most 194 |

**Reproduction.** Run the focused physics and biology tests, then the
render checks and the idle measurement. Set `SPACEWARS_CLOCK_ARTIFACTS`
to an output directory outside the checkout for the PNG and SVG captures.

```sh
cargo test --locked --profile ci -p scenario-clock --lib evergreen
cargo test --locked --profile ci -p engine-client --bin engine-client -- evergreen
cargo test --locked --profile ci -p scenario-clock --lib idle_evergreen_cost -- --ignored --nocapture --test-threads=1
```

Before burial, on an AMD Ryzen 7 9800X3D workstation with Linux and Rust 1.89.0, the
`ci` profile took a median 124 µs per Clock tick with the tree, including
57 µs in the arena step. Bare Clock took 3.5 µs. These are the medians
of five runs of 1,800 ticks after 120 warm-up ticks at 4∶3, Clock seed 9,
events off. The tree runs ranged from 114 to 177 µs per tick under other
workstation load. The test excludes rendering and says nothing about
cabinet frame rate.

### The spider on the digits

Issue [#382](https://github.com/aortez/space-wars/issues/382) puts the spider
of [the mechanics document](clock-spider-mechanics.md) on the actual digits,
in the run's arena. `scenarios/clock/src/spider.rs` is the adapter between
the two, and its module comment states the contract. The visit that comes
and goes by it, its rendering and its controls are the
[Spider visitor](#spider-visitor) section's, from
[#383](https://github.com/aortez/space-wars/issues/383). A test, or the
visit, admits a spider, sets its intent each tick and reads it back.

- **What it holds.** The frame, the floor the arena keeps under it, and the
  lit digit cells, through a proxy for each cell the face publishes. A cell
  carried by a rigid body in the arena itself, as a shared Falling's or
  Explosion's pieces are, has no proxy over that body: the spider holds the
  body through its own colliders, as it holds any support. A cell carried by
  a body in an event's own world, as a standalone Falling's or Explosion's
  are, gets a proxy like any other, posed and turned as the piece is drawn.
  Nothing else in the arena is a support. Soil, a fixture's balls, a visit's
  character and course and an event's pieces that carry no surface stay solid
  obstacles, and each refusal is counted as `foreign`. A departing cell
  carries what is already on it and takes nothing new, counted as
  `departing`.
- **Proxies.** A proxy is a kinematic body with one cuboid: the part of the
  cell's footprint inside the band it is drawn in and inside the room, between
  the rails and from the floor to the ceiling, posed in the surface's frame,
  so collision and attachment follow the drawn geometry. A cell drawn fainter
  than the surface contract counts as drawn, or carried out of the room, as a
  text Marquee sweeps the face past the rails, has none; a turned cell has
  one only while it lies within the room. Every moving tick the face is
  published early, once the active event has stepped and before the arena's
  step, so each proxy takes the pose the step ends at: a sliding cell carries
  the spider with the velocity it has, and a proxy born for a cell coming
  into view starts from where the cell stood. A cell being clipped reshapes
  its cuboid in place, keeping its collider and whatever holds it
  (`PhysicsWorld::set_cuboid`), and a retired cell takes its proxy away, so
  the spider loses that hold as from any support that has gone. The spider
  keeps at most **233** proxies, which keeps it within the room an event
  takes. Under ordinary readings the face draws at most 159 cells at once in
  the shipped fonts, during Falling's cross-fade in Sans. A reading
  retargeted every few ticks during Falling's return draws more, 323 at one
  every two ticks, and then the farthest cells from the spider go without,
  counted as `unproxied`.
- **The frame.** The two side rails, the ceiling on either side of a hatch
  four pitches wide above the middle of the face, and a beam just above the
  view spanning the hatch. The spider comes in by tying a line to the beam
  and letting it out through the hatch, and leaves the same way. The
  renderer draws the hatch while a spider is in the arena. The
  floor is the arena's own, kept under the spider as under a resting fixture,
  closed or open at the drain. A visit's course is not a support in this
  release.
- **Lifecycle.** The spider rides a departing cell until the cell is retired
  as it leaves its slot, or until it is carried off the cell's drawn part on
  the way, and then falls, or catches a cell of the new glyph within reach,
  which is another surface. A slide drops the glyph nine cells in 1.73 s on
  the cabinet, at up to 72 m/s², four weights of the room's pull. It goes at
  the display's pace, but the glyph is sized to the face, not the room, so
  its weights differ by display, as at the room's old pull: 1.55 s and five
  weights on the HyperPixel, 1.5 s and 5.3 at 16:9, 1.33 s and 6.7 at 4:1,
  and 2.58 s and 1.8 in portrait. The spider's legs keep up with it on every
  display: in six visits in each font at each of those five shapes, a ride
  on a cell above the bottom row ended within about 5 m, as the cell was
  retired at the band's edge or, with the spider hanging beneath it,
  carried it off its drawn part. A glyph replaced by a reading, font or
  format change is retired under it the same way. A glyph that comes between the
  spider and its anchor cuts the line, as `obstructed`. Seconds and the colon
  change nothing. A reading or setting applied while paused is published at
  once, and the spider reads `retired` for a cell it still holds the proxy of
  until the next moving tick takes it away. A tick that does not move time
  freezes it. A resize cancels it, because its frame is the old view's, and
  restarting or leaving Clock drops its world with the run.
- **The claim.** `Owner::Spider` is not a resident: it comes and goes, it is
  refused while the residents do not fit the view, and it rests, so the arena
  keeps a floor under it. Its budget is **239 bodies / 239 colliders / 1
  joint**: its body, five frame parts, the proxies and its line. It is
  admitted beside soil and one fixture, or a visit, and refused beside two
  fixtures and a visit, as Meltdown is. A start inside the frame, the floor,
  a drawn cell or anything else solid, or outside the room, is refused as
  `blocked` before anything is claimed.
- **Size and pace.** The spider's radius is 1.2 m, a little narrower than a
  lit cell's 3.2 m. It falls at the room's 18 m/s², and its weights are
  measured under it. It moves at a pace its legs keep up with at that pull,
  slower than the mechanic's defaults: on the cabinet it crawls at 3.2 radii
  per second and shoots its silk at 74. Its silk reaches across the room from
  the floor to the beam, and is let out at 4.6 radii per second and taken in
  at 2.8, or at whatever pace crosses the room in 6.5 and 8.7 seconds where
  that is quicker, so a small spider in a tall view still comes in and goes
  out within a visit. Its legs close with a surface within reach over 0.22 s,
  and after losing a hold it waits 0.33 s before catching again. All of these
  go at the display's pace elsewhere: it crosses the room in 5.8 and 7.8
  seconds on the HyperPixel and in 9.7 and 13 in portrait.

`ClockState` takes `admit_spider(position)`, `set_spider_intent(intent)`,
which is refused while a visit drives the spider, `spider_fixture_state()`
and `remove_spider()`, and reports `spider_accounting()`: spiders admitted,
refused, removed and cancelled, and visits departed and failed to leave;
`spider_state()` is the visit's published state, none for a spider a test
admitted. The fixture's state names what the legs hold and what the line is
tied to as a `Hold`: a surface with its id, source and whether it is
departing, a retired surface, a rigid body, a frame part or the floor. It counts the proxies, the cells without one, the rigid
bodies the spider may hold, the refusals of the last tick and the ticks the
spider has been in the arena, beside the mechanic's own state.

`spider/tests.rs` holds the contract, through every font and the wide,
narrow and portrait views. The route it takes is the acceptance fixture: up
to a digit on a line, along its underside across a cell seam, off the end into
a swing on the line, back up, and out with the old glyph when the minute
changes, with and without resident balls in the arena. Every hold is checked
against the published surface and the drawn face, every proxy against the
drawn part of its cell through a preview slide, and the proxies and rigid
bodies against every event's publication, visitors included. The rest covers
a departing cell passing within reach and never caught, a glyph replaced
under the spider, a glyph that comes between, a text Marquee sweeping the
face past the rails, the seconds and the colon, a resize, refusals, a visit
leaving the arena's settings behind, a blocked start, a proxy's first step,
the paused clock and the end of the run.

Known limits:

- A spider beside an event with its own solid face, as Aquarium's digit
  compound or Meltdown's refill beside its melted blocks, has proxies standing
  beside that event's bodies. The spider's visit excludes those events, so
  this is never seen in ordinary Clock.
- A cell sliding out of its slot carries the spider down with it as its drawn
  part shrinks at the band's edge, so the spider is carried off the drawn
  part before the cell is retired. A cell a text Marquee carries past a rail
  is clipped at the rail the same way, and the spider holding it is let go
  there, onto the rail.
- Beside a duck visit the floor is the visit's course, which the spider may
  not hold: it loses the floor as `Removed` when the visit starts and rests on
  the course as on any obstacle until the visit has gone.

The drawings come from an ignored test that records the acceptance route
and the entrance, at Clock scale in Classic. They are diagnostic drawings of
the physics state over the drawn face, not the Clock renderer. The dashed
blue outlines are the proxies.

```sh
SPACEWARS_CLOCK_SPIDER_CAPTURE=/tmp/clock-spider cargo +1.89.0 test --locked --profile ci -p scenario-clock --lib spider::tests::capture -- --ignored
cd /tmp/clock-spider
inkscape --export-type=png climb.svg slide.svg descent.svg
cd /tmp/clock-spider/route && inkscape --export-type=png frame-*.svg
ffmpeg -framerate 30 -i frame-%04d.png -vf "split[a][b];[a]palettegen=max_colors=64:stats_mode=full[p];[b][p]paletteuse=dither=none" -loop 0 ../route.gif
```

![Up to the cell on a line, along the underside and off the end into a swing](screenshots/clock/spider-arena-climb.png)

![The minute changes: the old 3 carries the spider out of its slot, and it falls past the new 4](screenshots/clock/spider-arena-slide.png)

| In through the hatch | The whole route, in real time |
| --- | --- |
| ![Tied to the beam above the hatch, the spider lets itself down into the room](screenshots/clock/spider-arena-descent.png) | ![The acceptance route from the floor to the fall, one frame every other tick](screenshots/clock/spider-arena-route.gif) |

### Composed Marquee effects

Choose **Marquee**'s recipe on the **Events** page of Clock's Scenario
Settings or of the pause menu's **Settings**. In the pause menu, its **Play**
shows the recipe now. Marquee is Off or one of the recipes below, and the
default is **Random**.
Play works even with Marquee or the profile Off: Off keeps the recipe it was
stepped from, Random or Text spin, and Play shows that one.

| Recipe | Content | Motion | Lighting |
| --- | --- | --- | --- |
| Random | Clock or saved message | One seeded concrete recipe per event | Chosen recipe |
| Clock chase | Live time | Anchored | Clockwise digit-outline chase, separate middle-bar pass |
| Clock wave | Live time | Whole digits bob along a wave | Color cycle |
| Clock spin | Live time | Entire face rotates around its center | Color cycle |
| Digit spin | Live time | Each digit rotates about its own pivot | Moving highlight |
| Text scroll | Saved message | Right-to-left traversal | Color cycle |
| Text ribbon | Saved message | Scrolling plus a per-cell ribbon wave | Moving highlight |
| Text spin | Saved message | Each letter rotates about its own pivot | Moving highlight |

The active recipe and message are captured when the event starts. A setting change is saved
for the next event; Preview deliberately replaces the current one. Each event
lasts 720 fixed ticks (12 seconds), with 45-tick handovers at either end. A clock
recipe animates the face's own cells, so it opens on the anchored pose and the
reading dissolves into its own animation; a text recipe brings its own content,
so the reading is carried clear of the frame and comes back the same way, as
["Returning digit cells to their places"](#returning-digit-cells-to-their-places)
requires. The dim anchors stay put throughout either one. Pause freezes playback. Time continues to be authoritative:
clock recipes rebuild their lit cells from the latest supplied reading, including
the colon and AM/PM, without advancing playback. Text never replaces the actual
time state. Completion, resize, restart, and preview replacement restore the
latest face and drop temporary content.

The Clock-local `presentation/` module separates content generation from effects.
Cells have immutable positions, glyph pivots, and stable lighting-route positions.
The selected clock-face glyphs and the code-native 5×7 text font feed the same recipe
sampler. The font accepts up to **32 ASCII bytes / 1,120 cells**, supports letters,
digits and basic punctuation, folds lowercase, and rejects empty, oversized, or
unsupported text. The default message is **SPACE WARS**. The shared
`ClockMarqueeMessage` type validates text at settings, CLI/protocol, and action
boundaries and stores at most 32 bytes inline. Text cells are built once when an
event starts, not each frame, and never create physics objects.

#### Custom text

**Random** is the default marquee option. Each admission chooses one of the seven
concrete recipes from the event seed, independently of scheduler randomness.
Consecutive repeats are allowed. Settings retain Random while active diagnostics
report the concrete recipe, which stays latched until the animation ends.
Existing saved explicit recipes retain their behavior.

Select one of the three **Text** recipes. To change its saved message in a running
client, pause Clock (with the controller, touch controls, or `host pause`), then:

```sh
spacewars-cli host pause                  # omit if already paused
spacewars-cli clock message "Hello, pi!"
spacewars-cli clock state                 # shows saved and active content separately
```

Open **Pause → Settings → Events** and press Marquee's **Play** to see the
new message immediately. Simply resuming an existing text event keeps its old
message until that event finishes. The command does not change the recipe,
automatic-event switches, profile, or pause state. Clock-digit recipes ignore
the message. Text entry is intentionally settings/CLI-only, not a gamepad editor.

Alternatively, with the client **stopped**, edit its existing `settings.toml`
(`$SPACEWARS_CONFIG_DIR/settings.toml`, or the platform config directory;
`~/.config/spacewars/settings.toml` on Linux). Add/change fields in the existing
`[clock]` section, preserving the other sections:

```toml
[clock]
marquee_preset = "text-ribbon"
marquee_message = "HELLO, PI!"
```

Messages must contain **1–32 ASCII characters**, including spaces. Supported
characters are letters, digits, spaces and `. , : - ! ? / '`. Lowercase is saved
and rendered as uppercase; spaces are preserved, but all-space text is invalid.
Oversized, unsupported, empty, and multiline messages are rejected, not truncated.
Existing settings without this field retain all other choices and default to
`SPACE WARS`. Invalid hand-edited TOML follows the existing settings recovery
policy: back up the original file and load defaults. Prefer the CLI for validated
edits without risking the other settings; a running client does not hot-reload TOML.

The CLI waits for application and disk-save confirmation. If saving fails it
returns an error and reports the message as effective only for this session.
Fix the filesystem problem and repeat the same command to retry the save.

#### Effect sampling

A recipe has a fixed set of optional passes: wave in content space, pivoted
rotation, fit/scroll placement, then rectangular clipping. Lighting samples the
original coordinates, so a highlight moves with the content rather than becoming
accidentally screen-anchored. A glyph wave translates the letter; a cell wave
deforms its corners like a ribbon. Whole-content and per-glyph rotation use
different pivots. Rotations are 2D. Color Cycle now shares the palette sampler.

Each frame is sampled from original content and elapsed ticks, never integrated
from the previous rendered pose. Content buffers are reused when time changes;
clipping uses an eight-vertex stack buffer. Only visible cells become ordinary
filled `RenderPolygon`s in the existing draw list. There are no new shaders,
textures, physics objects, or growing trails. Both render paths consume the same
geometry. Raster polygon fill uses one span per row so translucent cells do not
double-blend along internal triangulation edges.

The initial recipe catalog is intentionally small and typed. New messages or
recipes can reuse these passes; a general scene graph, 3D projection, arbitrary
user-authored effect graphs, and concurrent event scheduling are outside this slice.

Digit Slide adds the first time-change trigger, using the shared non-overlapping
lifecycle and a bounded event-local representation. More time-change effects or
flashlights can follow without moving wall-clock reads into animations.

## Public controls and synchronized captures

Run on the machine hosting `engine-client` (on the Pi, via SSH):

```sh
spacewars-cli clock state --json
spacewars-cli clock events --json
spacewars-cli clock trigger falling --json
spacewars-cli clock wait --phase falling --event-id 1 --min-phase-tick 45
spacewars-cli screenshot /tmp/clock-falling.png
spacewars-cli clock wait --phase reforming --event-id 1 --min-phase-tick 35
spacewars-cli screenshot /tmp/clock-reforming.png
spacewars-cli clock wait --lifecycle idle --event-id 1
spacewars-cli clock trigger color-cycle --json
spacewars-cli clock wait --event color-cycle --phase cycling --event-id 2 --min-phase-tick 72
spacewars-cli screenshot /tmp/clock-color-cycle.png
spacewars-cli clock wait --lifecycle idle --event-id 2
spacewars-cli clock trigger meltdown --json
spacewars-cli clock wait --event meltdown --phase melting --event-id 3 --min-phase-tick 163
spacewars-cli screenshot /tmp/clock-melting.png
spacewars-cli clock wait --event meltdown --phase draining --event-id 3 --min-phase-tick 22
spacewars-cli screenshot /tmp/clock-draining.png
spacewars-cli clock wait --lifecycle idle --event-id 3
spacewars-cli clock trigger duck --json
spacewars-cli clock wait --event duck --phase running --event-id 4 --min-phase-tick 140
spacewars-cli screenshot /tmp/clock-duck.png
spacewars-cli clock wait --event duck --phase resetting --event-id 4 --min-phase-tick 5
spacewars-cli clock wait --lifecycle idle --event-id 4
spacewars-cli clock trigger marquee --json
spacewars-cli clock wait --event marquee --phase presenting --event-id 5 --min-phase-tick 180
spacewars-cli screenshot /tmp/clock-marquee.png
```

Use the event ID returned by `trigger`, not necessarily `1`. For robust remote
captures, run wait and screenshot in the same SSH session; do not manually race
the animation or sleep a guessed duration. A screenshot captures the next
available rendered frame, not an exact simulation tick.

`clock state` uses schema version **43** and reports scenario-instance revision,
event ID, lifecycle (`idle`, `active`, `cooldown`), active event kind, event-local
phase (`falling`, `reforming`, `cycling`, `melting`, `draining`, `opening`, `running`,
`exiting`, `resetting`, `presenting`, `sliding`, `raining`, `growing`, `snowing`, `settling`, `clearing`, `warning`, `exploding`, `arriving`, `leaving`, `closing`), pause state, profile, schedule, current
reading/target digits, active font, palette RGB, physics counts, floor ownership mode, the run's `arena`, its `digit_surfaces`, and typed live `settings`.
Kind and phase are null
outside an active event. `phase_tick` counts ticks in the event's current phase,
or in idle/cooldown when no event is active. The embedded event catalog includes
trigger type, enablement and per-kind automatic-ready ticks; `clock events` displays it.
These diagnostics do not affect `ui state` revisions. The optional `meltdown`
object is present only during Meltdown (including its reform phase). It reports
initial/waiting/airborne cells, occupied water columns, active spill parcels,
capacity-limited ticks, and pooled, in-flight (`spilling_microunits`), drained and
reclaimed volume. In-flight volume and parcel counts include impact spray,
uncovered floor strips and drain spills. `drained_microunits` includes material
exiting as either water or solid blocks; `exited_solid_microunits` is the solid
**subset**, not an additional term in the conservation sum. One full-size digit
cell equals 1,000,000 micro-units; an
AM/PM pixel is 32,400. `initial_microunits` reports the total source volume and
`solid_microunits` reports the volume still in waiting/airborne cells. Use these
area-weighted values rather than multiplying cell counts by 1,000,000.
`solid_microunits` plus pooled, spilling, drained and reclaimed material must equal
`initial_microunits`, within three micro-units of independent rounding. Reclaimed volume
is explicit reform cleanup, not drainage. Idle and other events report null.
`displaced_microunits` reports occupied body space in the displacement lab,
in cell-equivalent area units; it is **not water** and is excluded from that
accounting sum. The added volume, displacement and spill fields default to zero when
reading older payloads.
Meltdown also reports `floor_open_milli` (0–1000), `floor_load_milli` (average
floor-water depth in thousandths of world units), and `floor_motion_deferrals`.
These are zero in custom water labs and fixed player courses, and default to zero in older payloads.
The optional `duck` object reports entrance side, position in thousandths of
render world units, grounded state, jumps, cleared/total obstacles, door openness
in thousandths, and outcome (`exited`, `fell`, `timed-out`). It is present only
during Duck; position is null before spawn and after despawn. Outcomes remain
available during reset, not as a persistent event history.
Its additive `navigation` object includes the reproducible course seed,
`jump_profile` (`careful` or `flowing`), behavior
(`warming-up`, `measuring-run`, `running`, `turning`, `exiting`, `approaching`,
`jumping`, `landing`, `blocked`), sprite facing,
left/right wall-tag counts, accepted calibration/sample counts, measured jump
height/run speed (thousandths of world units or units/second), flight ticks,
target surface index (`target_obstacle`), body radius, ticks since spawn, and exit visibility. Measurements are
null until sampled. `left_to_right` remains the **entrance side**; use
`navigation.facing_right` for the current direction. Cleared obstacles count the
current crossing's surface transitions; total jumps include warm-up jumps. Navigation fields retain
the final controller state during reset, not a claim of a still-live body.

The optional `spider` object is present while a spider visits; the
[Spider visitor](#spider-visitor) section lists its fields. `clock wait`
accepts its phases (`descending`, `crossing`, `climbing`, `crawling`,
`swinging`, `recovering`, `leaving`) with `--event spider`, matched against
the visit rather than the timed event, as a crow's are.

`navigation.planning` adds `pattern` (`platforms`, `terraces`, `two-jump`,
`shortcut`, `parkour`), surface count, current physical support (null when
airborne or despawned), generation attempts/fallback status, measured acceleration,
confirmed landings, undershoots, overshoots, wrong-surface landings and rejected
plans. The rejection reason is `too-narrow`, `too-high`, `out-of-range`, or
`obstructed`. An active plan reports source/target indices, takeoff/landing **feet**
positions in thousandths of render world units, predicted flight ticks and cruise
speed. The overlay shifts these feet positions up by the radius to show the body
center. Plan/counter diagnostics remain available during reset, alongside the
outcome. This is a bounded snapshot, not an accumulating trace.

`running_jumps` counts executed running takeoffs, `moving_landings` counts
confirmed landings above 15% of measured run speed, and `flowing_fallbacks`
counts running-plan refusals/aborts that use the careful planner (separate from
`fallback_course`, which concerns generation). Plans expose `running_takeoff`
and optional `next_target`: the latter is a feasible second link at planning
time, not a commitment to execute it regardless of the actual landing. Older
payloads without these fields default to Careful, false/null and zero counts.
`skipped_platforms` counts intermediate platforms bypassed by **confirmed**
landings, not proposed shortcuts or merely passing overhead. A fallback course
reports its actual Platforms pattern. Older payloads default to Platforms and
zero skips.

The optional `navigation` fields default when absent. Both text and JSON
`clock state` show these diagnostics.
The optional `marquee` object reports the active recipe, content, cell/group
counts, progress in thousandths, scrolling/waving flags, rotation target and
lighting mode. `settings.marquee_preset` and `settings.marquee_message` are the
configured choices for the next event; they can differ from the currently active
content. `settings_pending` covers queued settings and background persistence;
the acknowledgement waits for saving without blocking the UI. `settings_error` is
non-null if those settings could not be persisted. Outside Marquee its diagnostics
are null. The optional `digit_slide` object reports old/new digits, changed slots,
eased progress in thousandths, and whether this is a manual preview; it is null
after completion or cancellation. The optional `chess` object reports a visit
to the chess board while there is one, and `chess_run` the run's match in
hand, its last departure and its last refusal, between visits as well
([Seeing the board in the real client](#seeing-the-board-in-the-real-client)).
`chess_run` and the visit's time and ending default to null or zero when
reading older payloads. Use matching client and CLI builds. Version 43 adds
[Night Sky](#night-sky), its automatic switch and `night_sky` diagnostics.
Version 41 adds
[Calendar](#calendar), its automatic switch, `week_start`, the current
`calendar` display and the catalog's `blocked_by_calendar` reason.
Version 40 added [Counting Sheep](#counting-sheep), the `counting_sheep` switch and visit
diagnostics and the catalog's `blocked_by_sheep` flag. Version 39 added
Game of Life, the `life_preset` setting and suspension diagnostics. Version 38
adds the Fireside Cocoa event, the `snow_amount` setting, and deep snowpack
diagnostics (`deep_drift` and `peak_drift_milli`).
Clock requests and replies must use the current schema. The internal
Clock action payload is version 23.
Event ordinals 0–9 are unchanged. Cell Swap is 10, Snow is 17, Evergreen is
18, Cocoa is 19, Game of Life is 20, Santa is 21, New Year is 22,
Counting Sheep is 23, Calendar is 24 and Night Sky is 25. Configure contains a little-endian
u32 switch mask (bits 0–25, one per event, with unknown bits rejected),
validated recipe and rain-amount bytes, a `show_date` byte (0/1),
font ID, rotation (0/1) and nonempty four-bit font-pool bytes, a crow-water-tolerance
byte (0 Varied, 1 Shy, 2 Hardy), a lamps byte (0 Steady, 1 Lively), a theme byte
(0 Auto, 1 Normal, 2 Christmas), a duck-brains byte (0 Mix, 1 Neural, 2 Scripted),
a snow-amount byte (0 Varied, 1 Flurry, 2 Deep), an afterglow byte (0 Off,
1 Pinpoints, 2 Embers, 3 Ghost digits, 4 Constellations, 5 Random), a Life preset byte
(0 Random, 1 Bloom, 2 Quick, 3 Rewind, 4 Long rewind), a week-start byte
(0 Monday, 1 Sunday) and 1–32 message bytes. Kind 10 carried a theme
on its own in version 14 and is not reused. Reading actions contain either three time bytes or those
same bytes followed by a little-endian u16 year and u8 month/day. Actions of
any other version are rejected. Observation version 2 appends `show_date`, year/month/day
to the existing time/format fields; an absent date is four zero bytes.

The `arena` object reports the run's shared rigid arena. Its `accounting` gives
the owners holding the arena now (`claims`, of which `residents`), the bodies,
colliders and joints in its world, and over the run the claims `granted`,
`released` and `refused`, its `steps` and `worlds`, `layout_incompatible`, and
`last_remap` (`exact`, `clamped` with the number `moved`, or `declined`).
`refused` counts the previews, player joins and fixtures the arena turned away.
The schedule leaves out events the arena would refuse, and `clock trigger` fails
one before it reaches the arena, so neither counts. `claims` lists each owner in
the order it claimed the arena (`visit`, `event` with its kind, `soil`,
`fixture` with its index, `spider`, `crow` or `stranded`), whether it is a
resident, and its bodies and colliders beside its budget. `floor` counts the
floor the arena keeps under resting residents while no visit's terrain is
one; the claims and the floor together
account for everything in the world. `last_step` is the arena's last step: wall,
collision-detection and solver time in microseconds, CCD substeps, active and
sleeping bodies, candidate and contact pairs, and contacts. It is null before the
first step. `limits` gives the most claims and residents the arena holds at once,
and its capacity in bodies, colliders and joints. Each catalog entry's
`blocked_by_arena` is null, or the reason the arena would refuse that event now:
`residents`, `capacity`, `layout-incompatible`, or `placement` when Tanks or
the chess board finds no safe place. `clock trigger` then fails with
`action-unavailable` and the arena's notice. Text `clock state` prints the
arena's counts, claims, run totals and last step, and `clock events` shows each
event's refusal.

`clock message TEXT` requires a paused active Clock. The raw request
includes schema version 43, `message`, `expected_scenario_revision`, and
`expected_message`.
The CLI fetches both guards automatically; `--expect-scenario-revision` can pin
the instance explicitly. Only the message is changed, using the latest values
for other settings. Invalid text, a changed instance/message, an unpaused or
inactive Clock, and pending host controls are rejected. The response acknowledges
the queue; `ControlClient::wait_for_clock_message` confirms application and save,
with the same bounded polling/deadline behavior as event waits. Restart/resume
may supersede a queued request; an acknowledgement is not a completion receipt.

`clock trigger` fetches state and guards the mutation with both instance revision
and event ID; `--expect-scenario-revision` and `--expect-event-id` override those
guards. The socket response acknowledges a pending request; the CLI additionally
waits for the next event to start. A subsequent host pause/restart may supersede
a pending trigger. `clock wait` binds to the current instance by default and
fails if it changes. `--timeout` bounds the entire CLI operation. Structured
failures retain the current Clock state when available, including on timeout.
Wait predicates can combine lifecycle, kind, phase, event ID, and minimum phase
tick. A raw `clock trigger` request must include schema version 43, `event`
(`falling`, `color-cycle`, `meltdown`, `duck`, `marquee`, `digit-slide`, `rain`, `crow`,
`explosion`, `aquarium`, `cell-swap`, `grass`, `slot-machine`, `spider`, `coins`,
`tanks`, `chess`, `snow`, `evergreen`, `cocoa`, `life`, `santa`, `new-year`,
`counting-sheep`, `calendar` or `night-sky`), `expected_scenario_revision`, and
`expected_event_id`. Unknown events, missing guards, and old schemas are rejected.

### Night Sky

Pause Clock and choose **Events → Night Sky**, or run
`spacewars-cli clock trigger night-sky`. A 56-star multi-tier twinkling
starfield and two layered vertical Aurora Borealis curtains (a 5-band hero
curtain and 4-band background curtain with magnetic-zenith drapery rays) unfurl
across the interior wall behind the live digits over 2.5 seconds (casting a
subtle shifting emerald-cyan-violet reflection sheen across the tops of the lit
digits), play for 26.5 seconds with 14 shooting stars — including twin meteor
pairs and two flaring bolide fireballs — and fade serenely away over 3 seconds.

Each flaring bolide drops a real physical molten meteorite pebble directly into
Clock's shared `ClockArena` (`engine_rapier::SURFACE_GRAVITY`, 18 m/s²) with
live synchronized colliders for the anchored lit digit blocks and interior
walls. The glowing rock physically collides with everything in the room — the
digits, wooden floor, soil, evergreen trees, Christmas presents, visiting ducks
and courses, crows, and fixtures — illuminating each struck digit block with a
radiant shock-shimmer and cascading ricocheting sparks down through the digit
gaps and across the floor, before cooling to dark basalt and dissolving into
rising stardust motes. In Lively lamp mode, the corner lamps dim gently for
stargazing while resting and automatically swing their golden spotlights to
track each falling and bouncing meteorite through shared arena perception.

Night Sky leaves the digits and `DigitSurface`s intact, runs even when time is
unknown, and shares the room peacefully with visiting ducks, crows, resident
trees, presents, and Christmas string lights (waiting only when a spider holds
the arena). In automatic scheduling it
is weighted 3× higher during Clock night hours (`22:00–07:00`). The optional `night_sky` object on `clock state` reports `ticks`,
`strength_milli`, `star_count`, `active_meteors`, `meteors_seen`,
`bolides_seen`, `wake_embers`, `active_meteorites`, `meteorites_spawned`,
physical meteorite `digit_bounces` and `floor_bounces`, and decorative
`spark_bounces`.

### Santa Duck and Christmas presents

Around midnight on Christmas Eve (`Dec 24 23:59:15–59` hush, arriving at
`Dec 25 00:00:00` with a catch-up window through `00:30:59`, once per year;
always previewable from **Events → Santa** or `spacewars-cli clock trigger santa`),
Santa Duck enters through the room's hinged wooden door wearing a pixel-art
red-and-white Santa hat and carrying a velvet gift sack. Santa sets three to
four physical wrapped gift boxes beside the tallest resident evergreen (or on a
clear stretch of the wooden floor), gives two celebratory hops, and leaves
through the doorway while the presents stay behind in `ClockArena`
(`Owner::Presents`).

The presents follow a staged Christmas Day lifecycle:

- **Overnight (`Dec 25 00:00–08:59`)**: Boxes remain wrapped and protected from
  open floor drains (`Rain` / `Meltdown`) and newly raised `Duck` course banks.
  When live Clock starts on December 25 between 00:31 and 13:59 with
  automatic events and Santa enabled, it restores the presents beneath
  the tree after five seconds of play. If a timed event is running then,
  restoration waits until it finishes. A fresh Art Studio trial or Clock
  Launch preview starts with its own floor clear of gifts. Opening Art
  Studio in a paused Clock leaves that room and its presents intact.
- **Christmas morning (`Dec 25 09:00–13:59`)**: Contact with any visiting Duck
  (AI or player), Crow, or Stranded Spaceling pops a wrapped present open with
  a spinning ribboned lid and confetti burst. Opened boxes remain live physical
  rigid bodies that can be bumped around, tumbled, or knocked off cliffs/pits.
- **Afternoon cleanup (`Dec 25 14:00+`)**: Any boxes still remaining in the
  room crumble smoothly into `CLOCK_DIRT` deposited into `SoilHabitat` at their
  resting positions (where grass can also sprout).
- **On-demand preview controls**: `spacewars-cli clock presents seed|unwrap|decay`
  places wrapped boxes, unlocks morning visitor unwrapping immediately, or
  triggers the turn-to-dirt crumble on demand.

| Santa Duck admiring the wrapped pile under the tree | Presents remaining on Christmas morning |
| --- | --- |
| ![Santa Duck with hat, gift sack, and presents](screenshots/clock/santa-duck.png) | ![Wrapped physical presents beneath the lit evergreen](screenshots/clock/santa-presents.png) |

### New Year's Eve countdown, allied tank demolition, and fireworks

On December 31 (`23:59:30–49` hush, starting at `23:59:50` with a catch-up
window on `Jan 1 00:00:00–05:59`, once per year; always previewable from
**Events → New Year** or `spacewars-cli clock trigger new-year`), the face
switches to a centered, font-native 10-second countdown (`10..1`) with
expanding champagne shockwave rings and anticipatory floor spark fountains on
`3..1` while two allied Clock tanks beam down onto the floor flanks and aim
upward. At midnight, the outgoing year (for example `2026`) lights up solid
across the face and both tanks coordinate their fire to shoot out every single
digit block of the old year in mid-air with arcing shells, fireballs,
shockwaves, and vaporizing shards. Once the last block of the old year is blown
away, the four digits of the new year (`2027`) roll mechanically into place
slot-by-slot at full brightness in champagne gold as an opening triple-salvo
fireworks fan erupts overhead. After a twin skyward salute and tank beam-out,
Clock's Marquee ribbon sweeps `2027` off to the left and scrolls
`2027, AHH YEAHHH!` once across the face while fireworks burst overhead, then
sweeps live `00:00` time cleanly back in from the right into the 42-second
multi-salvo fireworks show (Chrysanthemum, Double Ring, Golden Willow, Palm,
Crackle Peony with crackling sub-bursts, Brocade Cascade falling glitter rain,
and a 5-rocket grand finale, all clipped cleanly above the floor and inside the
cabinet frame).

| 10-second countdown (`3`) | Midnight year reveal (`2027`) | Grand finale over live `00:00` |
| --- | --- | --- |
| ![Centered champagne countdown digit with pulse ring and floor fountains](screenshots/clock/nye-countdown.png) | ![Champagne-gold 2027 reveal with opening fireworks](screenshots/clock/nye-2027.png) | ![Five-rocket grand finale over live 00:00](screenshots/clock/nye-finale.png) |

## Verification

For repeatable event/renderer benchmarks and live host CPU-stage diagnostics,
see the [Clock performance lab](clock-performance-lab.md).

```sh
cargo test --locked -p scenario-clock -p spacewars-control -p spacewars-cli
SPACEWARS_KEEP_FUNCTIONAL_ARTIFACTS=1 xvfb-run -a \
  cargo test --locked -p engine-client --test ui_control_functional -- \
  --ignored --test-threads=1
```

See [functional tests](functional-tests.md) for display setup, coverage, and
failure artifacts. The same CLI works on the deployed Pi for phase-aware smoke
tests and screenshots.

### Rain validation (2026-09-13)

The seeded regression covers 72 complete events: eight seeds for each of Light,
Medium and Heavy at 1024×768, 800×480 and 480×800 aspect ratios. All 24 Light
cases leave the duck's entrance door closed; all 48 Medium/Heavy cases spawn one duck and record
an actual drain exit, rather than deadline reclamation. Every tick checks water
accounting and resource caps, and every event finishes with no bodies, colliders,
parcels or pooled water. Separate tests cover replay, backpressure, deadline
reclamation, resize, pause, replacement and rendering.

On `sw-picade-2` (Pi 4, 1024×768, raster scale 2.0), a Heavy preview showed a
floating duck at 60 FPS / 60 UPS and later returned to an idle, body-free Clock.
App Settings, restart, launcher return and relaunch were exercised on-device.
The normal A/B update also installed the restricted log reader; both bounded
history and live following worked without relying on the application's socket.
Demo/Varied preferences and the original volume were restored after testing.

![Heavy Rain and a passive floating duck on the Picade](screenshots/clock/picade-rain-floating.png)

### Managed-floor device validation (2026-09-13)

This checkpoint predates the responsive Rain floor described above; see the
2026-09-19 checkpoint below for those panels' device validation.

Deployed the matching release client/CLI pair to `sw-picade-2` with a fast update
(Pi 4, 1024×768, raster scale 2.0; no reboot). Device checks verified:

- Closed floor during Color Cycle and idle; Falling and Meltdown retain their
  opening through recovery, then return to a closed, body-free arena.
- The obstacle-course Duck owns its custom floor; previewing Rain replaces it
  with the managed drain and releases the old course's resources.
- Heavy Rain spawns a floating duck, preserves the opening and simulation state
  while paused, records an actual duck drain exit, and closes after cleanup.
- Restart during Rain begins a new Clock instance with a closed floor and no
  leftover bodies, colliders or water. The original saved preferences were
  restored byte-for-byte (Demo/Heavy Rain, existing event switches and volume).

The kiosk remained on the same process after deployment with zero unexpected
service restarts. A floating-duck sample reported 60 FPS / 60 UPS, 0.170 ms mean
host step and 7.416 ms mean frame preparation. These are live samples, not a
performance guarantee. Local validation passed 502 focused all-target tests,
12 real-client UI workflows on isolated Xvfb, strict Clock/common/control/CLI
Clippy, formatting, and the Rust 1.89 compatibility check.

The first interaction with an auto-started Clock intentionally returns to the
launcher. Device automation launched Clock manually before using its controls;
no auto-start timing or input behavior was changed.

| Ordinary closed floor | Managed drain during Heavy Rain |
| --- | --- |
| ![Closed Clock floor on sw-picade-2](screenshots/clock/picade-managed-floor-closed.png) | ![Open drain and floating duck on sw-picade-2](screenshots/clock/picade-managed-floor-rain.png) |

### Responsive-floor device validation (2026-09-19)

The ARM release build passed, and the new client/CLI pair was verified on
`sw-picade-2` after a user reboot. Installed SHA-256 values:

- Client: `7247e2425049d142cdc9353619e1af8de84f216d207b5e009c389f5da020b979`.
- CLI: `c6baf9ac659c02f8facfab7839991ce3f1d42ff27ec3347d5c4b6c2e16aaea59`.

Heavy Rain preview event 4 (seed 25769803779) started with an event-owned, closed
floor, reached `floor_open_milli=705` after six seconds, and later recorded one
duck spawn and physical exit. The closing floor was at 617 after about 34 seconds;
completion restored a closed floor with no event bodies/colliders. No source,
outlet or floor-motion deferrals were reported. A live sample showed about
60 FPS/UPS and a 0.358 ms mean / 0.420 ms p95 host step (1024×768, raster scale
2.0). A device screenshot was inspected. Demo/Heavy Rain preferences and 5%
volume were preserved; the settings file remained byte-identical.

This is an application smoke check, **not a clean hardware-health result**.
The fast installer encountered an I/O error while saving its known-good backup,
after the new app passed initial health checks; rollback could not run either.
After reboot, the installed binaries matched the new build and the kiosk stayed
on PID 401 with zero service restarts during the check. However, that boot also
logged USB over-current events, a USB disk reset/read error, ext4 recovery and an
unclean FAT boot partition. The over-current/error cluster did not grow during
the brief check. Recovery files were left untouched; USB/storage diagnosis and
any offline filesystem check remain separate follow-up work.

Subsequent power-isolation checks narrowed that caveat: booting without the
LCD's USB power connection produced no USB errors, but could not run the kiosk
without a detected display. Powering the LCD from a separate 5 V supply then
restored the normal displayed workload. Heavy Rain completed at 60 FPS/UPS,
including a physical duck exit and floor closure; more than 20 minutes of mixed
Clock events subsequently ran on the same PID with zero service restarts and no
USB over-current, disk-reset or I/O errors. The client/CLI hashes and saved
settings were unchanged. This implicates the shared USB power path without
identifying a specific faulty component; the unclean-filesystem warning still
needs a separate offline check. No power-protection settings were changed.

Actual Pi 4 captures with independently powered LCD (1024×768, raster scale 2.0):

| Closed floor | Loaded/open floor and duck | Late runoff/closing |
| --- | --- | --- |
| ![Closed responsive floor](screenshots/water/picade-responsive-floor-closed.png) | ![Open responsive floor during Heavy Rain](screenshots/water/picade-responsive-floor-open.png) | ![Responsive floor closing after Rain](screenshots/water/picade-responsive-floor-closing.png) |

### Digit Slide verification

Local validation (2026-09-10): all **921 workspace/all-target tests** passed on
Rust 1.89; all **20 real-client UI workflows** passed on the local X display.
Strict Clippy passed for Clock/common/control/CLI on the installed stable
toolchain. Landscape/portrait slide captures and both settings pages were
visually inspected. These are local checks, not device performance claims.

Picade validation (2026-09-10): deployed to the Raspberry Pi 4 at 1024×768,
raster scale 2.0. Inspected the live controls, manual preview, and an automatic
16:05 → 16:06 transition: only the last digit moved, no physics objects were
created, and the ordinary face returned after completion. The kiosk remained
healthy with no service restarts, and device time synchronized through NTP.
Restored the existing Demo profile/event switches and left volume at 5%.
Unpaused status samples were approximately 34 FPS and 60 updates/sec; there is
no matching pre-change measurement, so this does not establish a regression
or a 60 FPS rendering guarantee. A controlled Pi 4 rendering baseline is a
useful follow-up before heavier effects.

```sh
cargo test --locked -p scenario-clock digit_slide
SPACEWARS_CLOCK_ARTIFACTS=target/clock-slide-captures \
  cargo test --locked -p engine-client digit_slide_clips -- --nocapture
SPACEWARS_KEEP_FUNCTIONAL_ARTIFACTS=1 \
  cargo test --locked -p engine-client --test ui_control_functional \
  clock::digit_slide -- --ignored --test-threads=1
```

Injected readings cover ordinary minute changes, midnight/noon, 12-hour leading
blanks, duplicate/skipped/backwards readings, pause, new-target cancellation,
disabled/busy behavior and no delayed backlog. Scheduling tests check that slide
activity does not consume the periodic RNG or postpone its deadline, including
preview replacement and changes to the profile. Rendering/cleanup are checked
at four aspect ratios; raster captures at 800×480, 480×800 and 1280×720 verify
motion, untouched digits and exact restoration. The real-client workflow covers
both controls pages, controller navigation, guarded disabled previews, cleanup,
restart/relaunch and persistence. It waits for the durable completion state,
not for a busy CI runner to catch an animation shorter than a second; exact phase
and pause behavior are deterministic tests.

On a running client, use **Pause → Settings → Events → Digit Slide → Play**,
or `spacewars-cli clock trigger digit-slide` from idle.
`clock wait --event digit-slide --phase sliding` is useful interactively, but
may miss the short phase; use its event ID and `--lifecycle idle` to confirm
completion reliably. Device validation/deployment is tracked separately from
these local checks.

### Meltdown local validation (2026-09-09)

This subsection records the original inward-current implementation. Its >99%
drainage result and timings are historical, not acceptance criteria for the new
level-driven model. Current validation and benchmarks are in [water design](design/water.md).

The workspace/all-target suite passed **869 tests**, with 15 display-dependent
workflows ignored in that command. The five Clock workflows were run explicitly
on the local X display and passed. Strict Clippy passed for the Clock/common/
control/CLI packages; client Clippy completed with existing unrelated warnings.
The final launcher layout was rechecked through the Color Cycle workflow and
an 800×480 pointer test after screenshot review caught an overlapping new row.

Focused tests verify seeded motion, nonnegative/conserved pool volume, more than
99% drainage before reform, pause and latest-time recovery, all event replacements,
resize in every phase, and repeated cleanup at aspect ratios 0.25, 0.75, 800/480
and 4. Raster checks at 800×480, 480×800 and 1280×720 require visible water during
the effect and no water after recovery; the same draw lists reach the vector path.
Five real Clock UI workflows pass locally, including Meltdown's switches,
disabled-event preview, pause, restart/relaunch and state diagnostics.

The reproducible release benchmark runs 24 seeded events at each of three sizes:

```sh
cargo run --locked --release -p scenario-clock --example meltdown_benchmark
SPACEWARS_CLOCK_ARTIFACTS=/tmp/clock-captures \
  cargo test --locked -p engine-client meltdown_reaches -- --nocapture
```

On this desktop with Rust 1.89, the 72 events (612 simulated seconds) had a
per-size step p95 of 0.0009 ms and draw-list p95 of 0.0042–0.0043 ms. The largest
observed step was 0.0028 ms. Peak usage was 88 cells, 128 wet columns and 416
draw primitives, with at most 0.000028 cell-volumes reclaimed at the deadline.
The injected `08:08` face is deliberately dense. These timings exclude
rasterization, presentation and host work; they are not device FPS measurements.

At that original validation date, Meltdown had not been deployed to a Pi.
The AM/PM validation below records the later Picade deployment; it does not
retroactively validate the original inward-current timings.

### AM/PM event validation

The AM/PM regressions exercise both letters in Falling and Meltdown at portrait,
Picade and HyperPixel aspect ratios, plus a very wide layout. They verify shared
pixel geometry, two compound letter bodies, real motion/rotation, floor-only
conversion, area-weighted water conservation and reclamation, and exact final
face recovery. Noon/midnight and both 12/24-hour format transitions are tested
during the falling/material phase and during reformation. Zero-duration pause,
seeded replay, preview replacement, resize and restart retain no stale label.
The development water-lab source budget and live label are unchanged.

The real client rendering test exercises raster and vector paths at 800×480,
1024×768 and 480×800, including noon/midnight changes and pixel-exact recovery.
Its optional captures are local test-renderer artifacts, not a Pi deployment:

```sh
cargo test --locked -p scenario-clock meridiem
SPACEWARS_CLOCK_ARTIFACTS=/tmp/clock-meridiem-captures \
  cargo test --locked -p engine-client --bin engine-client meridiem_events_reach
```

For manual testing, choose **12-hour** for Time on **Pause → Settings → Look**,
then play **Falling** and **Meltdown** from **Events**. Change time format
during the event to check its recovery.

Local validation (2026-09-12, after integrating main's rendering changes):
**463 selected tests passed**, with four existing ignored tests, across
Clock/common/control/CLI and the client unit suite. Rust 1.89 workspace/all-target
checking, formatting and strict Clock/common/control/CLI Clippy also passed.
All **nine real-client Clock UI workflows** passed on the workstation's X display.

Pi 4 validation (2026-09-12): application-only deployment to `sw-picade-2`,
1024×768 with raster scale 2.0. Matching client/CLI checksums were verified;
the kiosk remained active with no automatic service restarts. Phase-aware CLI
captures show the two PM letters tumbling, their small Meltdown pixels falling,
the water phase without an anchored duplicate, and the recovered face. Falling
used 27 bodies / 95 colliders for the captured reading and released them before
reformation. Normal Meltdown used no bodies/colliders; sampled volume sums
differed from the initial material by at most one micro-unit. Duck's entrance
disappeared while the duck stayed active, and the event later reported `exited`
before returning to idle with no bodies/colliders.

These are actual device screenshots, captured through `spacewars-cli screenshot`,
not test-renderer artifacts. They are phase samples, not exact-tick captures or
a performance benchmark:

- [Falling PM letters](screenshots/clock/picade-meridiem-falling.png)
  and [reformation](screenshots/clock/picade-meridiem-reforming.png).
- [Meltdown pixels](screenshots/clock/picade-meridiem-melting.png),
  [water phase](screenshots/clock/picade-meridiem-water.png), and
  [recovered PM face](screenshots/clock/picade-meridiem-recovered.png).
- [Duck entrance opening](screenshots/clock/picade-duck-entrance-opening.png)
  and [entrance gone while the duck continues](screenshots/clock/picade-duck-entrance-gone.png).

The device was left running the **12-hour Demo** profile with all six events
enabled. Volume remained 5%, unmuted; autostart and the performance overlay were
left enabled. No other Pi was updated.

### Duck local validation

These measurements predate
[#894](https://github.com/aortez/space-wars/issues/894), which moved the duck
to the world's pace: about half its full pace on the three displays, with its
windows counted in its own time and a 68-second visit whose exit appears after
39 s. Seconds and ticks here are at its full pace.

The original Duck workspace/all-target suite passed **875 tests** (16
display-dependent workflows ignored); all **six Clock UI workflows** were then
run explicitly on the local X display and passed. Strict Clippy passed for
Clock/common/control/CLI.

For the calibrated platform-planning upgrade (2026-09-11), the deterministic
physics sweep covered **1,792 generated courses** across seven aspect ratios:
**20,202 confirmed landings**, no short/long/wrong-surface landings, no falls or
timeouts, and no fallback generation. Exits occurred at event ticks 1296–1492
(21.60–24.87 seconds). The ordinary suite runs 224 of those courses; an explicitly
ignored stress test covers the other 1,568. These are local tests, not device
performance measurements or a guarantee for every possible seed.

**124 Clock/common/control/CLI tests** and **289 client tests** passed (the
two extended stress tests and one existing client test are ignored by default).
The release Duck UI workflow passed under Xvfb with both profiles (including the
Flowing overlay), covering diagnostics, pause, preview replacement, exit,
cleanup, restart and relaunch.

The pre-authored-course baseline comparison (commit `65db26f`, before shortcut
selection and the landing-margin refinement) used **448 identical course/seed/aspect combinations
per profile** (seeds 0–63 across the same seven aspect ratios). All 896 runs
exited and cleaned up without falls, timeouts or missed landings. Careful's
5,163 confirmed landings and Flowing's 7,587 total **12,750 physical landings**.
The course, physics tuning, calibration and exit gate are held constant.

| Metric | Careful | Flowing |
| --- | ---: | ---: |
| Mean first-wall arrival, including warm-up | 9.278 s | 8.125 s |
| Mean nearly-stopped ticks before first wall, after calibration | 13.42 | 2.50 |
| Running takeoffs / confirmed landings | 0 / 5,163 | 5,886 / 7,587 |
| Careful fallbacks | 0 | 1,701 |

“Nearly stopped” means grounded below 5% of measured run speed. Flowing arrived
at the first wall **12.4% sooner**, with **81.4% fewer nearly-stopped ticks**.
Of its running jumps, 4,160 had a feasible second running link when planned;
that link is still replanned after actual contact. These are behavior metrics,
not CPU benchmarks or guarantees for unseen courses. The 20-second exit gate
means whole-event completion time is not a useful speed score: a faster duck
instead completes more crossings while it waits.

Additional tests preserve the explicit Careful fixture replay, identical
calibration across profiles, constant-speed arc endpoints in both directions,
takeoff revalidation, and recovery from an injected lost-speed takeoff through
the careful fallback. Rendering and debug-overlay checks exercise both profiles.

A 32-visit mixed-personality replay (20 Careful / 12 Flowing for seed 42) checks
that both styles appear, each remains
fixed for its entire event, and an identical seed reproduces every diagnostic
snapshot. A forced-Careful run alongside it verifies identical course geometry,
entrance side, event IDs and scheduling deadlines. The client override parser
also tests forced Careful, forced Flowing and default/mixed behavior.
The mixed-default live UI workflow also passed under Xvfb using the debug client.

Fixed single-platform, stepped and gap fixtures run at all seven aspect ratios.
Every confirmed landing must match the planned collider's actual physical
support. Every course must complete its initial traversal and tag the far wall,
exit and release all bodies. Once the exit opens, the duck may leave before
finishing its return crossing; a second wall tag or three complete traversals
are no longer required. The aspect-4, seed-79 regression exercises that early
departure with one completed crossing. Separate fault injection
verifies short, long and wrong-surface classifications, refusal of impossible
plans, bounded retries and timeout cleanup. Forced generator exhaustion checks
the fallback course at every aspect ratio; pause, resize, replacement and
overlay-on/off simulation equivalence are covered too.

Raster captures were reviewed at 800×480 and 1024×768, including a trajectory
overlay capture. Automated render checks also cover portrait and verify the
actual exit-frame pixels before/after the timer.

The authored-course regression suite adds a one-jump-planner ablation: on the
Two-jump fixture, aiming for the platform center leaves no running continuation,
while lookahead chooses an earlier, slower landing that preserves one. Solver
tests then require actual consecutive running takeoffs **and confirmed landings**,
without stopping between them, in both directions. The Shortcut fixture must
actually bypass a platform and land on the second in both directions; Careful
must still finish via adjacent platforms. Separate checks reject an obstructing
platform and a too-narrow shortcut destination. Skip counters only advance after
confirmed target contact, and every jump must begin grounded.

The normal pattern matrix covers four seeds × four patterns × seven aspects ×
two profiles (224 runs). Its extended sweep covers seeds 4–31. Both enforce
zero missed landings/falls/timeouts, the initial far-wall tag and traversal
(counting skipped links), bounded bodies and complete cleanup. Rendering tests
cover all four patterns with both personalities at four resolutions.

The combined **1,792-run** sweep passed: **21,418 confirmed landings**, including
**7,066 completed running-jump pairs** and **958 confirmed platform skips** for
Flowing; Careful skipped none. The fixed Two-jump fixture completes five running
pairs per visit, and the Shortcut fixture skips five platforms per visit, at both
800×480 and 1024×768 aspect ratios. These totals include return crossings while
waiting for the exit; they are not counts of distinct platforms.

```sh
cargo test -p scenario-clock authored_routes -- --nocapture
cargo test -p scenario-clock skips_an_intermediate -- --nocapture
cargo test -p scenario-clock lookahead_preserves -- --nocapture
cargo test -p scenario-clock seeded_patterns -- --nocapture
cargo test -p scenario-clock authored_pattern_stress -- --ignored --nocapture
```

Formatting, diff checks, the host `pi-kiosk` feature check and strict Clippy with
`--no-deps` for Clock/common/control/CLI passed. Dependency-inclusive Clippy
encounters an existing `collapsible_else_if` warning in
`engine-rapier/src/spaceling.rs`; no unrelated physics code was changed.

The retained hurdle/pit regression test runs **32 seeds at seven aspect ratios**
(0.25, 0.6, 0.75, 1024/768, 800/480, 1280/720, and 4). Every run must complete its
calibration, tag both walls, jump all three obstacles on every crossing, exit,
and release every body. Each jump must start from physical support; door
visibility/openness and spawn/despawn are checked at exact simulation ticks.
Separate tests alter the actual actuator speed, jump height and gravity to check
the estimates, disturb a warm-up flight to verify rejection/retry, reject invalid
and outlier samples, and inject a fall/unjumpable wall for bounded cleanup.
Pause, time changes, resize, repeatability, and replacement by every other event
are covered too. Raster tests at 800×480, 1024×768, 480×800, and 1280×720 check
visible duck pixels and exact restoration of the normal frame, with fewer than
300 draw primitives; the same frames reach vector
presentation. The real-client Duck workflow checks both settings pages, disabled
previews, controller navigation, phase telemetry, pause, exit, and restart/relaunch.
It does not need to catch the brief door animations on a busy machine.

```sh
cargo test --locked -p scenario-clock events::duck -- --nocapture
cargo test --locked -p scenario-clock platform_seed_stress -- --ignored --nocapture
cargo test --locked -p scenario-clock jumping_profiles_compare -- --nocapture
cargo test --locked -p scenario-clock jumping_profile_stress -- --ignored --nocapture
SPACEWARS_CLOCK_ARTIFACTS=/tmp/clock-captures \
  cargo test --locked -p engine-client duck_course_reaches -- --nocapture
SPACEWARS_CLOCK_ARTIFACTS=/tmp/clock-captures \
  cargo test --locked -p engine-client duck_planning_overlay -- --nocapture
```

These are scripted real-physics tests, not wall-clock sleeps. `--nocapture` prints
the seeded matrix's success count and earliest/latest exit ticks. The original
one-pass implementation fails the new wall-tag regression by opening its exit
at tick 371 after spawn, before the required 1,200-tick delay.

**This Duck upgrade has not been deployed or tested on the Pi.** Ask before
deploying; another task may be testing there.

### Marquee local verification

The workspace/all-target suite passed **895 tests** (18 display-dependent
workflows ignored). All **eight Clock UI workflows** passed explicitly on the
local X display. Strict Clippy passed for Clock/common/control/CLI; client
Clippy completed with existing unrelated warnings. No device deployment was made.

```sh
cargo test --locked -p scenario-clock presentation
SPACEWARS_CLOCK_ARTIFACTS=target/clock-marquee-captures \
  cargo test --locked -p engine-client marquee_recipes_render -- --nocapture
SPACEWARS_KEEP_FUNCTIONAL_ARTIFACTS=1 \
  cargo test --locked -p engine-client --test ui_control_functional \
  clock::marquee_recipes -- --ignored --test-threads=1
cargo run --locked --release -p scenario-clock --example marquee_benchmark
```

Core checks cover every recipe at four aspect ratios, immutable physical/time
state, stable chase paths, font limits, pivot semantics, clipping, deterministic
sampling, pause, changed settings/readings, and exact cleanup. Raster captures
cover all seven recipes at 800×480, 480×800 and 1280×720, check visible content,
and compare draw lists with the vector path. The real-client workflow verifies
launcher/live controls, controller-style navigation, disabled preview, pause,
latched active recipes/messages, settings persistence, completion, restart and
relaunch. Message tests cover invalid text, stale guards, paused-only edits,
settings migration/backup, unchanged active content, and a forced disk-save
failure followed by a successful same-message retry. Maximum-length custom
content remains bounded and clipped; the public validator and font agree on
every ASCII character. CLI help/argument validation and the real-client custom
text screenshot were also checked locally.
The release workload measures simulation and draw-list construction only, not
rasterization/presentation or device FPS. No timing thresholds are unit-test gates.

On this desktop with Rust 1.89, the 252-event run (181,440 ticks / 3,024 simulated
seconds) had per-recipe draw-list p95 values of **0.0060–0.0128 ms**, with a maximum
of 250 draw primitives across the recipes and sizes with the default message. These are local
CPU construction costs, not Pi or end-to-end latency measurements.

**Marquee has not been deployed or tested on the Pi.** Ask before deploying.

### Spider visit qualification (2026-11-01)

Issue [#384](https://github.com/aortez/space-wars/issues/384) is the
completion gate for [#162](https://github.com/aortez/space-wars/issues/162):
proof that the ordinary spider visit of [#383](#spider-visitor) delivers
its route with the actual climbing and silk physics, readable rendering and
a bounded lifetime. The proof is `spider/tests/qualify.rs` beside the
visit's own tests, the route envelope below, the captures of the
[Spider visitor](#spider-visitor) section, and the benchmarks.

**Route envelope.** Every supported view and font over six seeds, from the
ignored probe `spider::tests::qualify::probe_route_envelope` (the same
visits `probe_visit_sweep` prints one line each for), measured again for
[#894](https://github.com/aortez/space-wars/issues/894) at the world's
18 m/s², with the spider at each display's pace. A visit's length is from
its admission to its departure, given as the median and the longest of the
six; "left at" is the median age at which they started leaving. The budget
is 65 s on the cabinet with up to 22 s more for the way out, 58 s and 20 s
on the HyperPixel, 50 s and 17 s at 4:1 and 97 s and 33 s in portrait;
nothing failed to leave.

| View | Font | Departed | Swung | Fell | Visit (s) median / longest | Left at (s) |
| --- | --- | --- | --- | --- | --- | --- |
| 800×480 | Classic | 6/6 | 6/6 | 1/6 | 39.8 / 44.4 | 29.9 |
| 800×480 | Matrix | 6/6 | 6/6 | 0/6 | 39.0 / 40.0 | 31.7 |
| 800×480 | Sans | 6/6 | 6/6 | 1/6 | 38.8 / 48.4 | 31.8 |
| 800×480 | Serif | 6/6 | 6/6 | 1/6 | 39.4 / 54.4 | 32.5 |
| 1024×768 | Classic | 6/6 | 6/6 | 0/6 | 44.9 / 47.6 | 32.3 |
| 1024×768 | Matrix | 6/6 | 6/6 | 1/6 | 46.4 / 48.7 | 32.7 |
| 1024×768 | Sans | 6/6 | 6/6 | 1/6 | 47.3 / 55.0 | 32.7 |
| 1024×768 | Serif | 6/6 | 6/6 | 0/6 | 46.6 / 49.2 | 33.7 |
| 4:1 | Classic | 6/6 | 6/6 | 6/6 | 34.2 / 58.7 | 26.8 |
| 4:1 | Matrix | 6/6 | 6/6 | 0/6 | 35.5 / 48.5 | 26.4 |
| 4:1 | Sans | 6/6 | 6/6 | 0/6 | 35.4 / 46.8 | 26.3 |
| 4:1 | Serif | 6/6 | 6/6 | 0/6 | 34.7 / 40.5 | 25.4 |
| 480×800 | Classic | 6/6 | 6/6 | 0/6 | 72.2 / 72.8 | 47.9 |
| 480×800 | Matrix | 6/6 | 6/6 | 1/6 | 66.8 / 71.0 | 52.2 |
| 480×800 | Sans | 6/6 | 6/6 | 0/6 | 65.6 / 66.7 | 52.8 |
| 480×800 | Serif | 6/6 | 6/6 | 0/6 | 70.9 / 87.9 | 52.1 |

Every visit swung at least once. Falls are landings on the floor, every one
recovered from: after a line cut by a cell coming between the spider and its
anchor, after a hold its legs let go as `overloaded`, or, in the 4:1 view in
Classic, when the entry's swing sets the spider down on the floor under the
low digits, which ends that climb at once and sends it up by the floor's own
route.

**What the tests prove.**

- The drawn line is the physical one, every tick: exactly one line
  primitive per silk line or shot, from the body to the anchor the physics
  has, and nothing of the spider drawn once it has gone. The published
  `anchor` and `shooting` agree with the fixture.
- The spider stays on the drawn face while the digits move: through a
  minute change by a contiguous forward minute, the old glyph slides out
  under the spider, which rides the departing cell with its legs' hold
  inside the cell's visible footprint and on a drawn cell every tick, is let
  go as the cell is retired at the band's edge or carries it off its drawn
  part, recovers, and departs; the time shows the new minute.
- Visits repeat within their budgets beside residents: three automatic
  Demo visits beside the fixture's three balls, the spider's claim within
  its budget and the arena within capacity every tick, at most one joint,
  at most 233 proxies, one physical step a tick, the balls still there
  after each, the reuse delay set once per departure from its own tick, and
  one world all along.
- A first visit makes the run its world, kept for the run; two fixtures and
  a duck visit leave the spider no room, which the catalog reports as
  `capacity`, and a preview meanwhile is turned away by the visitor rule
  before the arena is asked, changing nothing: the duck's visit goes on
  untouched.
- Off admits no spider in two minutes while a manual preview still does;
  Calm brings one in after its idle wait.
- From #383: exact replay, bounded drawing, the schedule and reuse delay,
  busy notices for a duck, a crow, a player's duck, Rain and Meltdown,
  exclusion both ways for every kind, the time changing under a crawl and a
  swing, a way out that keeps going from under the spider ending in a
  reported failed exit, pause, disable, resize, residents preserved. From
  #382: every hold against the published contract and the drawn face,
  proxies against every event's publication, retirement under the spider,
  a glyph coming between, the frame, refusals, the paused clock and the end
  of the run. From #381: the mechanic's own contact, reach, grip, slack and
  taut swings, reeling, line replacement, release velocity, occlusion and
  anchor removal.

**Caps and timing.** 65-second budget, 11-second reserve, the way out
reckoned at 11 seconds plus the climb to the ceiling at the reel's pace
and the crawl along it, 22 seconds of exit grace, 233 proxies, one line at
a time, the spider's arena budget of 239 bodies, 239 colliders and one
joint. Clock's silk crosses the room in at most 6.5 seconds down and 8.7
up, the spider crawls at 3.2 radii a second, and a swing lets out at most
three pitches of line.

The benchmarks and the Picade's visits below predate #894's move of the
visit to the world's pace, when a visit lasted about half as long, 20 to 29
seconds.

**Benchmarks.** `./benchmark-clock.sh --cases spider` runs one visit per
cycle of the budget, the exit grace and the cooldown in the headless client,
with the digits' proxies reposed as the seconds change. On the development
workstation at 1024×768, raster scale 1, three independent 69-second runs
each (CPU-only: no drawing, upload or vsync):

| Case | step ms/frame | scene | prepare | total | worst row p95 |
| --- | --- | --- | --- | --- | --- |
| idle | 0.004–0.006 | 0.024–0.028 | 1.72–1.94 | 1.75–1.97 | 2.93–3.27 |
| spider | 0.026–0.041 | 0.023–0.032 | 1.68–2.08 | 1.73–2.15 | 2.82–3.04 |
| residents | 0.008–0.014 | 0.023–0.031 | 1.69–2.05 | 1.72–2.10 | 2.85–2.98 |

The spider's physics, its frame and up to 233 proxies cost about 0.02–0.035
ms a tick here, over the empty arena's step; the frame's cost is the raster
preparation of the face in every case.

**Picade (2026-11-02).** The same source (`8e7a9ed3`, the pull request's
head), built by the Yocto recipe for `raspberrypi-spacewars` (release,
aarch64, `pi-kiosk-gpu`; `engine-client` SHA-256
`d49ae20519ab58df20781b284b6244ad7d9a7eecc3bf3beec3245d45d287075c`,
compatibility `cbf51bf0…`), on `sw-picade`: Raspberry Pi 4 Model B Rev 1.4,
Linux `6.6.63-v8`, HDMI 1024×768 at 60 Hz, FemtoVG on V3D 4.2.14.0 with Mesa
25.1.6, renderer preference `raster` at scale 1, the cabinet's own settings
(24-hour, Classic, Calm, twelve event switches; the spider defaulted to On).
The fast updater refused the cabinet's installed runtime (`de3ca81f…`, an
image from `e150c7a6`, before the OS manager's development installs), so
nothing was installed: the bundle's client and CLI ran from tmpfs under the
kiosk unit through a runtime drop-in with a copy of the settings, and the
kiosk was returned to its installed client afterwards.

Three previewed visits (`spacewars-cli clock trigger spider`), the third
beside the floor's soil resident, each departed with `failed_exit=false`. The
first, screenshot-free, made the run's world and left after 1257 arena steps
(21.0 s). The second, with a screenshot at every phase change (the captures
in the [Spider visitor](#spider-visitor) section), came down the beam line in
2.4 s, climbed under the digit by the hatch, fell and recovered from the
floor, climbed on two more digits, entered a swing under the 9 at 10.5 s,
decided to leave at 11.0 s, shot a line to the ceiling's right at 14.0 s,
crawled along the ceiling to the hatch as the clock turned 17:50 beneath it,
and was gone at 23.4 s (1 climb, 1 fall, 2 recoveries, 50 proxies). The
third, screenshot-free, climbed at 2.9 s, swung from 4.0 to 5.7 s, crawled
over the digit including a crossing at 14.6 s, fell and recovered at 15.8 s,
left from 16.9 s by a line to a digit and then to the beam, and was gone at
22.5 s (3 climbs, 1 swing, 2 falls, 2 recoveries, 52 proxies). The CLI polled
the published state twice a second throughout; the live `status` window
spanning the third visit reported a step of 2.3 ms mean, 3.1 ms p95 and 6.8
ms max, and frame intervals of 16.67 ms mean, 16.81 ms p95 and 18.2 ms max.

Four basic KMS traces of 240 loops, without screenshots (`spacewars-cli host
render-trace start`/`read`; intervals from consecutive `flip_kernel_us`,
skipped refreshes from `flip_sequence`; loop CPU is the CPU-observed loop
time, not GPU execution):

| Trace | Completed flips | Mean Hz | Interval p95 / max (ms) | Skipped refreshes | Loop CPU mean / max (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| First visit, descent | 240 | 60.004 | 16.668 / 16.702 | 0 | 4.75 / 7.85 |
| Third visit, descent | 240 | 60.004 | 16.668 / 16.675 | 0 | 7.26 / 10.78 |
| Third visit, crawling (7–12 s) | 240 | 60.004 | 16.668 / 16.684 | 0 | 7.30 / 10.52 |
| Third visit, leaving (17–22 s) | 240 | 60.007 | 16.668 / 16.681 | 0 | 7.29 / 12.59 |

CPU-only benchmarks on the same cabinet with the kiosk paused in the
background, the copied script and the tmpfs client: 1024×768, raster scale 1,
seed 7, 69 simulated seconds after two of warm-up, three independent
processes per case. The governor stayed `ondemand`; readings before and after
each run ranged over 66–76 °C and 1.1–1.5 GHz, so throttling is not ruled
out.

| Case | step ms/frame | scene | prepare | total | worst row p95 |
| --- | --- | --- | --- | --- | --- |
| idle | 0.074–0.076 | 0.125–0.129 | 7.14–7.32 | 7.34–7.53 | 8.23–8.63 |
| spider | 0.281–0.291 | 0.136–0.141 | 7.13–7.37 | 7.55–7.80 | 8.85–10.04 |
| residents | 0.127–0.134 | 0.125–0.129 | 7.15–7.35 | 7.41–7.62 | 8.69–9.03 |

The spider's physics, frame and proxies cost about 0.21 ms a tick on the Pi
4 over idle's step, with at most 95 bodies and colliders in the fixture; the
frame's cost is the raster preparation of the face in every case, about 7.2
ms there, and the live display held every refresh in the traced windows.

## Device captures

The stored captures retain their original RGB pixels; their alpha channels were
repaired to make them fully opaque in browsers.

Captured on the local Raspberry Pi 5, 800×480 LinuxKMS software output with
raster scale 2.0 (2026-09-06). The captured fall reported 60 FPS / 60 updates per
second and 17 bodies / 47 colliders; reforming and idle reported zero physics
objects. These are observations for this scene, not a performance guarantee.
Pause/resume, restart, stale-request rejection, and automatic Demo events were
also exercised on the device, with no kiosk service restarts.

[Initial face](screenshots/clock/idle.png)

| Falling | Floor contact |
| --- | --- |
| ![Lit bars tumbling](screenshots/clock/falling.png) | ![Bars on the floor](screenshots/clock/floor.png) |

| Reforming | Recovered |
| --- | --- |
| ![Bars returning to their anchors](screenshots/clock/reforming.png) | ![Latest time restored](screenshots/clock/recovered.png) |

| Discoverable settings | Raster-compatible AM/PM |
| --- | --- |
| ![Clock event profile setting](screenshots/clock/settings.png) | ![Twelve-hour clock with pixel AM label](screenshots/clock/twelve-hour.png) |

### Event mix and Color Cycle

The multi-event build was also deployed and checked on the same Pi on
2026-09-06. Both automatic event kinds reported approximately 60 FPS / 60 updates
per second at raster scale 2.0. Color Cycle had zero bodies/colliders; the
captured Falling event had 20 bodies / 58 colliders, returning to zero during
reformation. Pause/resume preserved the color phase and resumed with the latest
time, including a minute change. Restart reset the event ID and palette, then
Demo automatically ran Color Cycle followed by Falling. The service reported
zero restarts. These are smoke-test observations, not a long-run benchmark.

| Individual event switches | Automatic Falling through the shared scheduler |
| --- | --- |
| ![Both Clock events enabled](screenshots/clock/events-settings.png) | ![Automatic Falling floor contact](screenshots/clock/events-falling-floor.png) |

| Color Cycle: violet | Color Cycle: gold |
| --- | --- |
| ![Readable violet Clock](screenshots/clock/color-cycle-purple.png) | ![Readable gold Clock after resuming](screenshots/clock/color-cycle-gold.png) |

[Pink phase](screenshots/clock/color-cycle-pink.png) ·
[Recovered cyan face with the latest time](screenshots/clock/color-cycle-recovered.png)

### Live controls

Verified on the Pi at 800×480, raster scale 2.0 (2026-09-06). Changing format,
profile and enablement while Falling was paused preserved its instance, event
ID, tick 159 and 19 bodies / 53 colliders. Preview & Resume replaced it with
Color Cycle without relaunching, immediately reduced physics counts to zero,
and returned to an idle cyan face. Disabled events remained previewable; the
original saved settings were restored after the check.

[Live Clock controls](screenshots/clock/live-controls.png) ·
[Falling preview](screenshots/clock/live-falling.png) ·
[Color Cycle replacing Falling](screenshots/clock/live-color-cycle.png)

The Grass introduction also starts a temporary sunlight opportunity. See
[ceiling timing, material ownership and measured decline](clock-ceiling.md).
