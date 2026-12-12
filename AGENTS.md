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

## Training runs on Garden

Train on `garden`, the machine with its own display, and not on the
development workstation, which other work keeps busy.

- A long run goes through the app, so the owner can watch it on Garden's
  screen. Build the tree there, install it and restart `spacewars-x11`.
  Auto-start's Clock training then starts a run, or resumes the one that this
  build wrote.
  [Training on a machine with its own display](docs/design/general-trainer.md#training-on-a-machine-with-its-own-display)
  has the service, the build command and the toolchain.
- A comparison of several builds or settings runs with `engine-agent` on
  Garden's command line, because the app shows one run at a time. Say that
  the screen will not show it, and give it few workers: the app's run gives
  up its own workers to other load.
- The workstation builds, runs the tests and plays single visits.
