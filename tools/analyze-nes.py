#!/usr/bin/env python3
"""Summarize paired nes_timing captures or compare nes_replay CSVs (see docs/nes-validation.md)."""

import argparse
import csv
import json
import math
from pathlib import Path
from typing import NamedTuple

SECOND = 1_000_000_000
FRAME_NUM = 178_683 * 44 * SECOND
FRAME_DEN = 2 * 236_250_000
START = 10
END = START + 600
COPIES = 4  # The current frame and three previous inputs in each datagram.


def deadline(seq):
    return (seq * FRAME_NUM) // FRAME_DEN


def slots(start, end):
    def first(second):
        return (second * SECOND * FRAME_DEN + FRAME_NUM - 1) // FRAME_NUM
    return range(first(start), first(end))


def quantile(sorted_values, percent):
    if not sorted_values:
        raise ValueError("empty sample")
    return sorted_values[math.ceil(len(sorted_values) * percent / 100) - 1]


def replay(paths):
    reference = None
    results = {}
    for path in paths:
        with path.open() as stream:
            rows = list(csv.DictReader(stream))
        if len(rows) != 720:
            raise ValueError(f"{path} needs 720 frames")
        trace = []
        for i, row in enumerate(rows):
            if int(row["frame"]) != i + 1 or row["warmup"] != str(i < 120).lower():
                raise ValueError(f"{path} invalid frame or warmup at {i + 1}")
            trace.append((row["state"], int(row["bytes"])))
            if reference is not None and trace[i] != reference[i]:
                raise ValueError(f"{path} differs from {paths[0]} at frame {i + 1}")
        reference = trace
        stats = {}
        for op in ("hash", "checkpoint", "restore", "save", "load"):
            times = sorted(int(r[op + "_ns"]) for r in rows[120:])
            stats[op] = [quantile(times, p) / 1000 for p in (50, 99)]
        results[str(path)] = stats
    return dict(frames=len(reference), final_state=reference[-1][0],
                max_bytes=max(size for _, size in reference), p50_p99_us=results)


class Slot(NamedTuple):
    sent: int
    echo: int
    incoming: int
    reply: int


def read_capture(path):
    result = []
    with path.open() as stream:
        for i, row in enumerate(csv.DictReader(stream)):
            if int(row["seq"]) != i or int(row["deadline_ns"]) != deadline(i):
                raise ValueError(f"{path} invalid sequence or deadline at {i}")
            s = Slot(*(int(row[key]) for key in
                       ("sent_ns", "echo_ns", "peer_request_ns", "reply_sent_ns")))
            if ((s.sent and s.sent < deadline(i)) or (s.echo and (not s.sent or s.echo < s.sent))
                    or bool(s.reply) != bool(s.incoming) or s.reply < s.incoming):
                raise ValueError(f"{path} inconsistent local timestamps at {i}")
            result.append(s)
    if len(result) < len(slots(0, END + 10)):
        raise ValueError(f"{path} needs at least 620 seconds including both margins")
    return result


def offset_bounds(a, b, window):
    """Bracket clock B minus clock A using positive transit times in both directions.

    Independent starts are fine. Use the tightest bounds over a short window,
    assuming the difference in clock rates is negligible within that window.
    """
    def upper(src, dst):
        # Forward requests and the responses to reverse requests travel src -> dst.
        return min(rx - tx for i in window for tx, rx in
                   ((src[i].sent, dst[i].incoming), (src[i].reply, dst[i].echo))
                   if tx and rx)

    lo, hi = -upper(b, a), upper(a, b)
    if lo > hi:
        raise ValueError("inconsistent clock bounds, check pair and timestamps")
    return lo, hi


def direction(src, dst, window, offset):
    rtts, delays = [], []
    skipped = lost = 0
    for i in window:
        local, remote = src[i], dst[i]
        if (remote.incoming and not local.sent) or (local.echo and not remote.incoming):
            raise ValueError(f"unmatched packet at {i}, check capture pairing")
        if not local.sent:
            skipped += 1
        elif not remote.incoming:
            lost += 1
        if local.echo:
            rtts.append(local.echo - local.sent)

        # Each later sample includes the three preceding button states. A reordered
        # packet can deliver a copy first. Keep the original local frame deadline.
        arrivals = (dst[j].incoming for j in range(i, i + COPIES) if dst[j].incoming)
        first = min(arrivals, default=None)
        delays.append(None if first is None else first - deadline(i) - offset)
    return rtts, delays, skipped, lost


def pair(a, b):
    if len(a) != len(b):
        raise ValueError("unequal captures")
    start_lo, start_hi = offset_bounds(a, b, slots(START - 2, START + 2))
    end_lo, end_hi = offset_bounds(a, b, slots(END - 2, END + 2))
    window = slots(START, END)
    # For each direction use the earlier plausible receive deadline at the
    # initial alignment. Do not resynchronize, so subsequent drift is included.
    ab = direction(a, b, window, start_lo)
    ba = direction(b, a, window, -start_hi)
    rtts = sorted(ab[0] + ba[0])
    delays = ab[1] + ba[1]
    skipped = ab[2] + ba[2]
    sent = len(delays) - skipped
    lost = ab[3] + ba[3]
    missing = delays.count(None)
    late = {d: sum(t is None or t > deadline(d) for t in delays) for d in (1, 2, 3)}
    # Provisional playtest target only. A late input isn't necessarily a visible stall.
    delay = next((d for d, count in late.items() if not missing and count <= 10), None)
    return dict(
        sent=sent, skipped=skipped, request_loss=lost, missing_echoes=sent - len(rtts),
        rtt_ms={p: round(quantile(rtts, p) / 1e6, 3) for p in (50, 95, 99, 99.9, 100)},
        drift_interval_ms=[round((end_lo - start_hi) / 1e6, 3),
                           round((end_hi - start_lo) / 1e6, 3)],
        missing_after_repeats=missing, late_by_delay=late, trial_delay=delay,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="mode", required=True)
    commands.add_parser("pair").add_argument("files", type=Path, nargs=2)
    commands.add_parser("replay").add_argument("files", type=Path, nargs="+")
    args = parser.parse_args()
    if args.mode == "pair":
        result = pair(*(read_capture(path) for path in args.files))
    else:
        result = replay(args.files)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
