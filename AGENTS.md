# Agent instructions

These apply to every agent and person working in this repository.

## Data stays out of the repository

The repository holds code, prose and the small files that code reads.
Experiment results, raw run data and device records stay on the owner's
workstation, and documents summarize them in prose. Raw evidence and recovery
exports stay on the workstation.

- Under `docs/`, a data file (JSON, CSV, text, HTML, a compressed archive and
  the like) stays under 256 KiB unless code reads it, and the check looks for
  the file's name in source files only. Markdown pages and screenshots are
  not data files. CI runs `.github/ci/check_docs_data.py` on every change.
- Nothing under `docs/` names a device: no serial numbers, MAC addresses, SSH
  keys or Wi-Fi credentials. Hostnames such as `sw-picade-2` are fine.
- A file that code reads is the one exception, and its pull request says which
  code reads it. When a change seems to need another committed data file, raise
  it with the owner first.
- `docs/data` keeps the files code already reads and small summaries of the
  last few experiments. Delete old results rather than adding to them; a
  deleted file stays in git history, and the document that cited it says so.
- Keep the current per-device fleet inventory and install schedules in the
  owner’s private notes. Public OTA docs summarize supported hardware,
  published releases and qualification results.
- OTA run records (`ota-<subject>-<date>.json`) live outside the repository.
  The OTA documents name them so the owner can find them locally.

## Don't change the game to make training pass

- Don't propose a change whose point is that a brain no longer has to learn
  part of the task. Mirrored senses, a held jump that repeats and a move
  that always runs at full speed are examples.
- How a duck's controls act is the game's design, the same for a brain and a
  person. A change to it is the owner's decision, not a training fix.
- When training fails where DirtSim's works under the same rule, find what
  differs before proposing anything.
- A higher score is not the goal. Say what the trained ducks do and whether
  that is the behavior we want.

## One world scale

Every scenario is a facet of Spacewars, so everything physical is made at
Spacewars' scale: a unit is a meter, mass is in tonnes, time is in seconds,
and the ground pulls `engine_rapier::SURFACE_GRAVITY`, 18 m/s².
`docs/design/world-scale.md` describes it.

- A scenario chooses its camera, not its scale or gravity, and it doesn't
  shrink or grow anything to suit its camera. Size a new thing in meters and
  tonnes, as it would be in Spacewars.
- Another scale is a deliberate exception, named with its reason in
  `docs/design/world-scale.md`, never a default. Raise a new one with the
  owner first.
- The page lists the scenarios still moving to the scale. Until one has
  moved, don't add to its own scale: no new gravity of its own, no gravity
  scale that makes up for another's, and no conversion of units at a
  boundary.

## Training rolls forward

Until the owner says that training must stay compatible across releases, an
update may discard saved training: runs, checkpoints and genomes. Don't write
or propose compatibility, migration or carry-over code for training data from
an earlier build. When a change makes saved training unusable, delete it. The
Clock duck trainer deletes the runs that another build wrote.

## Training runs off the workstation

Train on `framework`, the dedicated headless training host, and not on the
development workstation, which other work keeps busy.

- Long runs run headlessly on `framework` under `spacewars-trainer.service`
  (`engine-agent serve --auto-start` inside a cgroup v2 slice whose `cpu.max`
  quota the trainer polls dynamically). Build with the pinned Rust toolchain via
  `deploy/build-garden.sh` and deploy to `framework` rather than training on
  the workstation.
  [Headless remote training host](docs/design/general-trainer.md#headless-remote-training-host)
  describes the server, worker scaling and watch modes.
- Live display heads attach remotely to `framework.local:7878` via
  `engine-client --training-remote framework.local:7878` (or
  `SPACEWARS_TRAINING_REMOTE=framework.local:7878`). The former Ubuntu X11
  display/training box `garden` was retired on December 26, 2026; see
  [Training on a machine with its own display](docs/design/general-trainer.md#training-on-a-machine-with-its-own-display)
  for the X11 kiosk setup and build wrapper notes.
- A comparison of several builds or settings runs with `engine-agent` on the
  command line (`--watch-dir` or `engine-agent watch` lets heads inspect and
  overlay-race those runs alongside a live session). On a host also running
  another trainer, give the extra job few workers.
- The workstation builds, runs the tests, plays single visits and attaches
  remote heads (`engine-client --training-remote framework.local:7878`).
