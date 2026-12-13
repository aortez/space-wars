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
Both controllers stayed neutral. [#877](https://github.com/aortez/space-wars/issues/877)
still needs a replay with button presses, state operation timings, frame
pacing drift and Wi-Fi measurements before choosing an input delay.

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
