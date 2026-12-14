# Rust NES milestone validation

The December 2026 measurements cover Pi 4 and Pi 5 performance for network
play. The original M22h validation from 2026-08-18 used M22g commit
`0cac1eb` as its base, Rust 1.89 for builds and tests, Clippy 1.92 locally
and Clippy 1.89 in CI.

## Reproducible benchmark

`falling-benchmark` embeds the same pinned Falling ROM as the playable
scenario. It runs one full video/audio machine and one output-disabled machine,
then rejects any difference in scheduler work or authoritative state. Each
version-2 NDJSON row records the ROM identity, host OS/architecture, warmup and
measured frame counts, core and wall throughput, frame-time distribution,
output hashes, and final state hash.

Run the desktop artifact with:

```sh
cargo run --locked --release -p scenario-falling \
  --bin falling-benchmark -- 2000 120
```

The Yocto image installs the identical workload as:

```sh
falling-benchmark 2000 120
```

Core time measures `NesMachine::run_frame_with_input`; wall time additionally
includes benchmark-only video/audio checksum validation. Neither number
includes pacing, sleeping, a window, or an audio device.

## Pi 4 and Pi 5 headroom for network play

On 2026-12-13, a Pi 4 and a Pi 5 each ran the installed benchmark above
three times on Nightly 34 (`b47749f2`). Each run measured 2,000 frames per
mode after 120 warmup frames. The kiosk process was suspended during each
run and resumed without restarting. The ranges below span the three runs.

| Target and mode | Core frames/s | Core realtime | Wall realtime | p99 core frame |
| --- | ---: | ---: | ---: | ---: |
| Pi 4, full video/audio | 96.0–96.3 | 1.597–1.603x | 1.596–1.602x | 10.523–10.602 ms |
| Pi 4, headless | 105.6–106.0 | 1.758–1.764x | 1.758–1.764x | 9.578–9.678 ms |
| Pi 5, full video/audio | 227.5–228.3 | 3.786–3.799x | 3.783–3.796x | 4.416–4.473 ms |
| Pi 5, headless | 248.6–249.1 | 4.137–4.145x | 4.137–4.145x | 4.039–4.054 ms |

This workload gives the emulator 16.64 ms per NTSC frame. On the Pi 4,
one full frame and one headless replay would take about 19.8–19.9 ms
combined, using the mean core times from each run. That already exceeds
the budget before restoring a checkpoint or presenting the frame. Plan
for lockstep on the Pi 4 without relying on rollback to catch up. The same
estimate on the Pi 5 is 8.4 ms. Neither estimate measures rollback itself.

Both Pis and an x86-64 Linux release build produced the same **version 3**
final state hash, `7b52dbb9fa545b95`, in both modes. The ROM hash and the
full mode's video and audio hashes matched the August results below.
Both controllers stayed neutral in this speed test.

### After engine-nes catch-up and batching optimizations

Later on 2026-12-13, the same `sw-picade` (Pi 4) and `sw-picade-3` (Pi 5)
cabinets and the x86-64 desktop repeated `falling-benchmark 2000 120` under
the same suspended-kiosk procedure after adding untraced frame stepping,
cached cartridge bank offsets, catch-up tile-batched PPU advancement, and
catch-up quiet-span APU advancement.

| Target and mode | Core frames/s | Core realtime | Wall realtime | p99 core frame |
| --- | ---: | ---: | ---: | ---: |
| Pi 4, full video/audio | 505.8–509.9 | 8.416–8.485x | 8.385–8.454x | 2.101–2.287 ms |
| Pi 4, headless | 767.3–776.6 | 12.768–12.923x | 12.766–12.922x | 1.364–1.483 ms |
| Pi 5, full video/audio | 1,076.7–1,079.8 | 17.915–17.967x | 17.848–17.900x | 0.974–0.979 ms |
| Pi 5, headless | 1,607.1–1,611.9 | 26.741–26.821x | 26.739–26.819x | 0.629–0.646 ms |
| Desktop, full video/audio | 2,125.6 | 35.368x | 35.263x | 0.530 ms |
| Desktop, headless | 3,513.8 | 58.468x | 58.460x | 0.347 ms |

All runs reproduced the identical ROM (`16a4d7eebe1afc30`), video
(`4b44a595f473f325`), audio (`bb9fc7caa1f14dae`), and version-3 state
(`7b52dbb9fa545b95`) hashes with unchanged scheduler counts (`59,561,000`
CPU slots and `178,683,000` PPU clocks). On Pi 4, one full frame (~1.97 ms)
plus two headless replays (~2.60 ms) and a checkpoint restore (~0.1 ms) now
totals ~4.7 ms inside the 16.64 ms NTSC frame budget, opening the door to
short-window rollback on Pi 4 as well as Pi 5.

### Replaying input and restoring state

On December 13, the desktop and four Pis replayed one 720-frame recording
of scripted Start, direction and action button presses. Both controller
ports carried input. All five hosts agreed at **every frame**, ending at
`v3:f9716909b8772d13`. On each host, two additional emulator instances
restored the checkpoint and loaded the portable save respectively.
Both reproduced the source hash on every frame.
The largest save occupied 78,242 bytes of the 128 KiB resync budget.

Each cell gives the **median / p99 in microseconds** over the final 600
frames. These runs kept the kiosks active and emulated video and audio.
Checkpoint time includes hashing. Save time includes allocation and serialization.
Verification and CSV output are outside the measured calls.

| Target | State hash | Checkpoint | Restore | Save | Load |
| --- | ---: | ---: | ---: | ---: | ---: |
| Pi 4, first Picade | 71.6 / 109.2 | 111.4 / 208.9 | 80.5 / 184.3 | 466.8 / 667.7 | 545.5 / 780.4 |
| Pi 4, second Picade | 69.3 / 99.5 | 100.3 / 255.1 | 69.4 / 145.1 | 449.7 / 653.0 | 523.7 / 721.3 |
| Pi 5, Picade | 34.8 / 38.3 | 38.7 / 48.6 | 12.7 / 27.3 | 197.5 / 225.2 | 245.3 / 271.6 |
| Pi 5, Clock | 35.1 / 38.5 | 39.6 / 48.9 | 13.4 / 27.7 | 200.9 / 227.5 | 246.7 / 272.0 |

On both Pi 4s, restoring a checkpoint took under 0.2 ms at p99.
Replaying the extra frame dominates the cost of rollback. A resync also
needs to transfer the save, which the table excludes.

### Wi-Fi delay for a first playtest

**Try three frames (49.9 ms) for each Picade pairing.** The Clock links
need a better connection or a successful retest before starting. This is a
playtest recommendation for [#878](https://github.com/aortez/space-wars/issues/878).
No network game was running.

On December 13, each pair exchanged 72,120 requests over ten minutes
across both directions. Two disjoint pairs ran at a time, with the kiosks
active and no Bluetooth gamepad connected. A and B are the two Pi 4
Picades, C is the Pi 5 Picade, and Clock is the Pi 5 display.

| Pair | RTT median / p99 / max (ms) | Requests lost | Drift interval (ms) | Late inputs at 1 / 2 / 3 frames | Trial |
| --- | ---: | ---: | ---: | ---: | --- |
| A–B | 4.0 / 21.5 / 58.0 | 0 | +1.1 to +5.1 | 2,398 / 50 / 5 | 3 frames |
| A–C | 4.8 / 20.9 / 71.1 | 0 | −0.6 to +2.9 | 1,219 / 19 / 1 | 3 frames |
| B–C | 3.5 / 16.9 / 38.4 | 0 | −0.7 to +2.5 | 359 / 14 / 0 | 3 frames |
| A–Clock | 3.4 / 19.6 / 134.5 | 0 | −2.7 to +0.4 | 591 / 57 / 38 | Retest |
| B–Clock | 3.6 / 20.6 / 141.0 | 0 | −1.1 to +1.9 | 612 / 96 / 55 | Retest |
| C–Clock | 3.5 / 17.3 / 138.0 | 3 | −1.9 to +0.7 | 255 / 52 / 38 | Retest |

The provisional rule picks the smallest delay from one to three frames with
at most ten late inputs across both directions in ten minutes. Decline if
none qualifies or any input is missing after all four copies. This caps
the added delay near 50 ms and allows one late input per minute on average.
All three losses were recoverable in the model. Positive drift means the
second station gained time. Even the largest estimated drift over ten
minutes was under a third of a frame.

Median round trips alone would have admitted all six links. Each Clock
pair had bursts about 302 seconds apart. A brief startup check could miss
both bursts. During the later rounds the Clock used 2.4 GHz and the
Picades used 5 GHz. Passive observation during the last round showed no
matching scan event. The cause remains open. Repeat with an active
Bluetooth controller and verify delay and stalls in real play before
turning this rule into a startup policy.

## Reproducing the lockstep measurements

The [#877](https://github.com/aortez/space-wars/issues/877) examples run
independently of the kiosk. Build them in release mode for each target.
Keep the input recording and CSVs on the workstation.

```sh
OUT=$(mktemp -d "$HOME/nes-877.XXXXXXXX")
cargo build --locked --release -p scenario-falling --examples
cargo build --locked --release -p scenario-falling --examples --target aarch64-unknown-linux-gnu
```

Generate the scripted recording once. Each frame contains the two NES
controller masks in port order. Feed the same bytes to each host's
`nes_replay replay` over standard input and capture standard output.
The comparison checks every frame, including the 120 warmup frames.

```sh
target/release/examples/nes_replay record > "$OUT/input.bin"
target/release/examples/nes_replay replay < "$OUT/input.bin" > "$OUT/desktop.csv"
python3 tools/analyze-nes.py replay "$OUT/desktop.csv" "$OUT/pi4.csv" "$OUT/pi5.csv"
```

For a station pair, run the first two commands concurrently on opposite ends.
Use private IPv4 addresses with high UDP ports for `A` and `B`, and the
same fresh nonzero 64-bit hex run ID on both sides. Capture their standard
output on the workstation as `a.csv` and `b.csv` for the last command.
Each process writes its capture only after sampling.

```sh
nes_timing "$A" "$B" "$ID" 620
nes_timing "$B" "$A" "$ID" 620
python3 tools/analyze-nes.py pair "$OUT/a.csv" "$OUT/b.csv"
```

Each end sends one 24-byte UDP request per NTSC frame and immediately
echoes the peer's requests. The schedule uses the client's rational clock
rate averaged over two rendered frames. It skips missed slots. The middle
600 seconds measure round trips and request loss in both directions.
Near each boundary, the fastest transits in each direction bound the clock
offset assuming it changes negligibly in a four-second window. Subtracting
those offset intervals estimates relative pacer drift. This measures
independent deadlines under kiosk load, without the game's catch-up logic.

The delay model starts both pacers together and uses the earlier plausible
receive deadline in each direction. It assumes each datagram repeats the
previous three inputs. For each input, it compares the first arriving copy
with the deadline one, two or three frames ahead. It includes wake-up
latency, reordering and accumulated drift. A burst can make several inputs
late during one visible pause. These counts estimate exposure to stalls
before any in-game waiting or resynchronization.

## Original M22h results (August 2026)

The desktop was an AMD Ryzen 7 9800X3D running x86-64 Linux. The target was a
Raspberry Pi 5 Model B Rev 1.1 running the project's Poky 5.0.18 AArch64 image.
The Pi rows came from the installed `/usr/bin/falling-benchmark` while the kiosk
process was suspended and automatically resumed around each run.

| Target and mode | Frames/s | Core realtime | Wall realtime | p99 frame |
| --- | ---: | ---: | ---: | ---: |
| Desktop, full video/audio | 1,018.3 | 16.944x | 16.922x | 1.056 ms |
| Desktop, headless | 1,168.8 | 19.448x | 19.447x | 0.935 ms |
| Pi 5, full video/audio, 3-run range | 246.7-247.4 | 4.104-4.117x | 4.101-4.113x | 4.070-4.138 ms |
| Pi 5, headless, 3-run range | 273.0-277.0 | 4.542-4.609x | 4.542-4.609x | 3.632-3.698 ms |

All rows produced these deterministic identities:

```text
ROM FNV-1a 64:    16a4d7eebe1afc30
video FNV-1a 64:  4b44a595f473f325
audio FNV-1a 64:  bb9fc7caa1f14dae
state v2 FNV-1a:  87b71f4c3787d446
```

The initial ordinary release build measured about 3.72x realtime on the same
Pi. Fat LTO with one code-generation unit raised the installed full-machine
wall result to about 4.11x, a roughly 10.6% gain. An explicit Cortex-A76 target
was also measured and was approximately 3% slower, so it was rejected. The
accepted profile trades longer release links for runtime headroom without
adding target-specific code or changing machine state.

The installed benchmark SHA-256 was
`d231ce5a02fa4e6982b65a96cbf5e441bd543819b86a9a09a9d62bfc916bba5b`.
The A/B image build completed all 6,608 Yocto tasks, booted from `/dev/sda2`,
and returned `spacewars-kiosk.service` active with zero restarts after the
benchmark run.

## Pinned DirtSim comparison

The reference capture was rebuilt from DirtSim commit
`0db5f847e7c059b807eb982702ba26fe9f004bf9` on the same desktop, using the same
ROM, 100 warmup frames, 1,000 neutral-input frames, and the checked-in
`capture-dirt-sim.sh` tool. Its full mode measured 2,706.6 frames/s, palette
without APU measured 2,711.9 frames/s, and headless without APU measured
2,677.7 frames/s. The corresponding Rust run measured 1,019.6 frames/s with
video/audio and 1,172.3 frames/s headless.

This is an optimization comparison, not an assertion of equivalent work.
DirtSim and the Rust core have different APU, scheduler, framebuffer, and
hardware-accuracy models; the Rust full benchmark also leaves host RGB
conversion outside core timing. Exact visible Falling frames and RAM are
compared separately in `crates/engine-nes/REFERENCE.md`. The result establishes
that the safe scalar Rust implementation has ample target headroom while still
leaving a measured 2.3-2.7x throughput gap to investigate where workloads can
be made comparable.

## Build and lifecycle coverage

The local validation set passed:

```sh
cargo fmt --all -- --check
cargo test --locked --workspace --all-targets
cargo clippy --locked -p engine-nes -p scenario-falling \
  --all-targets --no-deps -- -D warnings
cargo check --locked -p engine-nes -p scenario-falling \
  --target aarch64-unknown-linux-gnu
cargo check --locked -p engine-client -p engine-nes -p scenario-falling \
  --target x86_64-pc-windows-gnu --all-targets
```

The new CI workflow repeats the formatter, core/golden/state tests, clippy,
bundled-ROM release benchmark, Linux workspace tests, native Windows checks,
and AArch64 core/scenario check without downloading a ROM or DirtSim.

Client tests cover the three-slot newest-frame handoff, one pending UI wakeup,
latest-state input, bounded catch-up, audio ring overflow/underrun/flush,
pause/restart/launcher/relaunch ownership, and a repeated 12-cycle worker/audio
start-stop soak. Desktop manual play previously confirmed native presentation,
controller input, 48 kHz audio, and live bounded-queue telemetry.

The remaining physical-device sign-off is a repeated Falling launcher/play/
pause/restart/launcher/relaunch soak on the Pi with its real gamepad and audio
output. This is deliberately recorded as a manual check rather than inferred
from the unpaced benchmark.

## Two-station play

Use **NES Library** with [two connected stations](nes-rom-library.md#play-at-two-stations).
Both stations must choose the same cartridge. Neither sends the image.
The host supplies controller 1 and the guest supplies controller 2.
Each runs its own emulator at NTSC speed from reset.

Before play, each client times 90 UDP probes spaced about one frame apart.
If at most one reply is missing and the longest round trip is at most
49.917 ms, each station proposes one frame of input delay when its 95th-percentile
round trip is under 24 ms, or two frames otherwise. Both use the larger delay.
A slower or lossier link fails the check. These probes cannot predict a
later Wi-Fi outage.

Each datagram carries the newest sample, seven previous samples, and a
one-byte frame-advantage hint so a peer running ahead slows down gently
without depending on link latency. When remote input is late, the emulator
predicts by repeating the last confirmed remote buttons up to four frames
ahead; if the real input differs, it restores a pre-allocated rollback slot,
replays the corrected frames headlessly (keeping live audio smooth), and
renders the present frame. Beyond four unconfirmed frames the emulator waits
and rebases its deadline after waiting. Every 120 confirmed frames the two
clients compare machine hashes. A mismatch counts as a defect even when the
guest recovers from the host's validated save at that confirmed checkpoint. A
repair is limited to 128 KiB. While playing, `spacewars-cli status` includes an
`nes=` JSON line with player, delay, frame, last agreed checkpoint, stall
count, resync count, rollback count, and peak rollback depth. A stall counts
once when the client is still waiting 80 ms after the last completed frame.
Shorter delays and deliberate pauses do not count. The game ends after six
seconds without progress during play.

### Desktop checks

`cargo test --locked -p engine-client --lib stations::nes` runs two cores
over simulated links with delayed, lost and reordered inputs, multi-frame
rollback bursts across 120-frame checkpoints, post-prediction divergence
repair, and latency-cancelled frame-advantage pacing. It checks both
controller bytes and every confirmed hash.
The [two-client workflows](stations.md#checks) generate a test cartridge
that reads both controller ports. They cover a different cartridge, a
pause, a peer leaving and a forced divergence. The fault runs only on a
debug loopback guest. It changes an input on frame 120, and the clients
must agree again at frame 240 with exactly one repair.

On December 13, 2026, two optimized Linux clients (under the initial lockstep
build before rollback) played the generated
cartridge in an isolated network namespace. Linux netem applied the
following one-way delays and packet loss on loopback, including control
traffic. Both clients started at 5 ms each way, chose three frames and
kept that choice as conditions changed. Stalls below are additional waits
in each phase as seen by one client. The two clients reported the same
counts in these tests.

| Added delay each way | Loss | Duration | Stalls, first run | Stalls, repeat |
| --- | --- | --- | --- | --- |
| 5 ms | 0% | 20 s | 0 | 0 |
| 5 ms | 0.5% | 180 s | 0 | 0 |
| 12 ms | 1% | 180 s | 4 | 3 |
| 20 ms | 2% | 180 s | 8 | 4 |
| 32 ms | 5% | 45 s | 2 | 1 |

The two clients agreed at all 301 checkpoints in the first run and all
302 in the repeat. Neither run needed a repair. On this setup, 5 ms with
0.5% loss was the last tested point with no visible waits. The runs varied
delay and loss together, so they do not establish independent limits.
A separate start with 30 ms each way failed the
connection check. A 420 ms complete outage during play produced one wait
on each client and matching hashes after recovery. A seven-second outage
ended play on both clients.

The repeat used a network audio priming depth of at least 1,536 samples,
about two frames at 48 kHz. When a wait drains the queue the callback
fades to silence and primes again. The ring remains capped at 4,096
samples. On the workstation, underruns fell from about 31,000 samples
per client to about 2,400. Both repeat clients also reached the cap and
dropped between 2,700 and 3,800 samples. The runs had different timing
and load. Neither establishes uninterrupted audio.

### Picade playtest

A Pi 4 and a Pi 5 ran the same owner-supplied two-player mapper 2
cartridge over Wi-Fi. Both used their own library copy. The test sent
virtual Player 1 button presses on each cabinet through the control API.
It exercised the two-player mode in the cartridge, including continues.

The first run chose three frames. Both clients reported 15 stalls and
agreed at every observed checkpoint through frame 17,040. The Pi 4 then
became unreachable from the workstation as well as the other cabinet.
Both clients timed out. Connectivity returned without a reboot or a
change to the Wi-Fi profiles.

The revised build declined one connection check and then started a new
game with three frames of delay. Over 606 seconds the test issued 1,152
scripted button presses per cabinet, plus menu input. Both clients
agreed at all 275 checkpoints from frame 360 through 33,240 and needed
no resync. They recorded 35 waits each. Pausing at either station stopped
the other. Both resumed and reached the next matching checkpoint. An
extra 110 seconds of play brought the totals to 328 matching checkpoints
through frame 39,600, 41 waits and no resyncs.

The audio queues peaked at 2,151 and 2,047 samples with no overflow.
The last readings before the pause test included roughly 3,100 and 2,500
underrun samples respectively. The Pi 4 also logged device errors.
The revised run took fewer screenshots. The differing load and network
conditions make the two cabinet runs unsuitable for isolating the effect
of the buffer change.

During part of the second run the workstation sent 470 pings to each
cabinet. Both replied to all of them. The median round trip was about
3 ms for both, but the longest was 6,534 ms on `sw-picade-2` and 9.48 ms on
`sw-picade-3`. Several spikes coincided with game waits. Follow-up checks
isolated those multi-second outbound stalls to `sw-picade-2`: they persisted
in Clock with Wi-Fi power saving disabled and reproduced on a separate
workstation access point, pointing to hardware or board firmware on that
specific Pi 4.

Repeating the same build and two-player cartridge on `sw-picade` (Pi 4) and
`sw-picade-3` (Pi 5) over the same home 5 GHz Wi-Fi passed the timing check
on the first try with three frames of delay. Over a 606-second scripted soak
(1,255 button presses per cabinet plus two-way pause/resume), both clients
agreed at all 306 observed checkpoints (frames 16,080 through 52,800) with
zero stalls and zero resyncs. Concurrent 1-second workstation pings (612 per
cabinet) stayed at 3.10 ms median / 11.5 ms max on `sw-picade` and 2.98 ms
median / 12.2 ms max on `sw-picade-3`. Over roughly 15 minutes of continuous
operation, audio queues peaked at 2,045 and 2,077 samples with zero overflows
and 298 (~6.2 ms) and 158 (~3.3 ms) underrun samples respectively.

A subsequent six-minute hands-on two-player session between `sw-picade` and
`sw-picade-3` ran with zero stalls and zero resyncs (236 audio underrun
samples, zero overflows on `sw-picade`). The three-frame input lag was
noticeable on a gamepad, but steady enough to play and adapt to.

After landing the `engine-nes` speedup and 4-frame rollback with p95 delay
selection, `sw-picade` (Pi 4) and `sw-picade-3` (Pi 5) repeated the same
two-player cartridge over home 5 GHz Wi-Fi. Both probes passed with zero
missing replies (`sw-picade` 8.4 ms median / 18.8 ms p95 / 33.4 ms worst;
`sw-picade-3` 10.3 ms median / 20.6 ms p95 / 29.3 ms worst) and negotiated
one frame of input delay (16.6 ms). Over a continuous ~30-minute session
(60-second scripted soak followed by live two-player play, 108,047 / 108,092
frames total), both clients agreed at all 900 checkpoints through frame
108,000 with zero stalls and zero resyncs. `sw-picade` absorbed 38 one-frame
rollbacks (0.035% of frames) and `sw-picade-3` absorbed 10 (0.009%), with
max rollback depth 1 on both. Across ~86.3 million audio samples per cabinet,
`sw-picade` recorded 587 underrun samples (~12.2 ms total, zero overflows,
one ALSA error) and `sw-picade-3` recorded zero underrun samples, 1,706
overflow samples (~35.5 ms total), and zero ALSA errors. Both players judged
the controls and responsiveness indistinguishable from local play. The
HyperPixel Clock pairing still needs a successful timing check and playtest.
