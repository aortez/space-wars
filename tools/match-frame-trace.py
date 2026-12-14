#!/usr/bin/env python3
"""Where the UI thread's frame goes, from the KMS frame traces of paired
whole-match captures (#194, #883).

Usage:
  match-frame-trace.py columns RUNS_DIR [--match REGEX]
  match-frame-trace.py cost-model RUNS_DIR GROUP
  match-frame-trace.py scene-size RUNS_DIR GROUP [--by COLUMN]
  match-frame-trace.py gap-rhythm RUNS_DIR GROUP

RUNS_DIR holds one directory per run, as tools/match-live-capture.sh writes
them. A run's group is its name without the trailing -rN, so worker-r1 and
worker-r2 are both in group worker. Only gameplay rows (marker 1) are read.

columns prints each trace column's mean a frame for every group. REGEX keeps
the columns it matches.

cost-model fits the UI thread's costs by least squares to what each frame
drew: indices drawn and culled, source draws and guarded polygons. It prints
each cost's fixed part and its part per thousand of each, and the fit's R².

scene-size sorts the frames by COLUMN (by default geometry_source_draws, about
one a shape) and prints each stage's mean in five equal groups of frames, with
its slope per thousand of COLUMN.

gap-rhythm tests whether the refreshes without a new picture keep a rhythm. A
gap is a drawn loop that follows a light drawn loop (under 12 ms of CPU) by
more than 25 ms. For each trial period from 80 to 1,100 ms it sums over traces
the gaps' Rayleigh power, |sum(exp(2 pi i t / period))|² / n, less its mean of
1 for times without a rhythm, and prints the strongest periods.
"""
import argparse
import cmath
import csv
import io
import math
import re
from pathlib import Path

TRACE_NAME = re.compile(r"trace-(\d+|final)\.txt")
COSTS = [
    "loop_cpu_ms", "app_scene_project_cpu_ms", "app_source_drop_cpu_ms",
    "geometry_encode_wall_ms", "app_scene_draw_cpu_ms", "app_plan_drop_cpu_ms",
]
TERMS = ["geometry_indices", "geometry_culled_indices", "geometry_source_draws",
         "geometry_guarded_polygons"]
STAGES = [
    "loop_cpu_ms", "app_host_publish_cpu_ms", "app_scene_project_cpu_ms",
    "app_scene_overlay_cpu_ms", "app_source_drop_cpu_ms", "app_before_render_cpu_ms",
    "app_scene_draw_cpu_ms", "geometry_encode_wall_ms", "gl_draw_cpu_ms",
    "gl_buffer_upload_cpu_ms", "app_plan_drop_cpu_ms", "femto_build_items_cpu_ms",
    "femto_after_items_cpu_ms", "flip_wait_wall_ms", "geometry_vertices", "geometry_indices",
    "geometry_culled_indices", "geometry_guarded_polygons", "geometry_stroke_rejections",
    "gl_draws",
]
REFRESH_MS = 1000 / 60


def group_of(run):
    return re.sub(r"-r\d+$", "", run)


def trace_rows(path, gameplay=True):
    text = path.read_text(errors="replace")
    start = text.find("loop,marker,")
    if start < 0:
        return []
    rows = csv.DictReader(io.StringIO(text[start:]))
    return [r for r in rows if r.get("marker") == "1"] if gameplay else list(rows)


def traces(root, group=None):
    """Yields (group, rows) for each trace, in run and trace order."""
    for run in sorted(p for p in Path(root).iterdir() if p.is_dir()):
        if group is not None and group_of(run.name) != group:
            continue
        for path in sorted(run.iterdir()):
            if TRACE_NAME.fullmatch(path.name):
                rows = trace_rows(path)
                if rows:
                    yield group_of(run.name), rows


def numbers(row, keys):
    try:
        return [float(row[key]) for key in keys]
    except (KeyError, TypeError, ValueError):
        return None


def columns(root, match):
    pattern = re.compile(match) if match else None
    by_group, names = {}, []
    for group, rows in traces(root):
        names = names or list(rows[0])
        by_group.setdefault(group, []).extend(rows)
    groups = sorted(by_group)
    print("| Column, mean a frame | "
          + " | ".join(f"{g} ({len(by_group[g])} frames)" for g in groups) + " |")
    print("| --- |" + " ---: |" * len(groups))
    for name in names:
        if name in ("loop", "marker", "flip_sequence") or name.endswith("_at_ms"):
            continue
        if pattern and not pattern.search(name):
            continue
        means = []
        for g in groups:
            values = [v[0] for v in (numbers(r, [name]) for r in by_group[g]) if v]
            means.append(sum(values) / len(values) if values else None)
        if all(m is None or abs(m) < 0.005 for m in means):
            continue
        print(f"| {name} | " + " | ".join("-" if m is None else f"{m:.2f}" for m in means) + " |")


def solve(matrix, vector):
    """Solves a small square linear system by Gaussian elimination."""
    n = len(vector)
    a = [row[:] + [vector[i]] for i, row in enumerate(matrix)]
    for col in range(n):
        pivot = max(range(col, n), key=lambda r: abs(a[r][col]))
        a[col], a[pivot] = a[pivot], a[col]
        if abs(a[col][col]) < 1e-12:
            raise ValueError("the terms are not independent")
        for r in range(n):
            if r != col:
                factor = a[r][col] / a[col][col]
                for c in range(col, n + 1):
                    a[r][c] -= factor * a[col][c]
    return [a[i][n] / a[i][i] for i in range(n)]


def least_squares(xs, ys):
    """Coefficients and R² of ys fitted to the rows of xs."""
    k = len(xs[0])
    normal = [[sum(x[i] * x[j] for x in xs) for j in range(k)] for i in range(k)]
    coef = solve(normal, [sum(x[i] * y for x, y in zip(xs, ys)) for i in range(k)])
    mean = sum(ys) / len(ys)
    residual = sum((y - sum(c * v for c, v in zip(coef, x))) ** 2 for x, y in zip(xs, ys))
    total = sum((y - mean) ** 2 for y in ys)
    return coef, (1 - residual / total) if total else 0.0


def cost_model(root, group):
    frames = [v for _, rows in traces(root, group) for v in (numbers(r, COSTS + TERMS) for r in rows) if v]
    if not frames:
        raise SystemExit(f"no traced frames in group {group}")
    xs = [[1.0] + [f[len(COSTS) + i] / 1000 for i in range(len(TERMS))] for f in frames]
    print(f"{len(frames)} frames of {group}; ms fixed and per thousand of each term")
    print("| Cost | Fixed | " + " | ".join(TERMS) + " | R² |")
    print("| --- |" + " ---: |" * (len(TERMS) + 2))
    for i, cost in enumerate(COSTS):
        coef, r2 = least_squares(xs, [f[i] for f in frames])
        print(f"| {cost} | " + " | ".join(f"{c:.3f}" for c in coef) + f" | {r2:.2f} |")


def scene_size(root, group, by):
    keys = STAGES + ([by] if by not in STAGES else [])
    frames = [dict(zip(keys, v)) for _, rows in traces(root, group)
              for v in (numbers(r, keys) for r in rows) if v]
    if len(frames) < 5:
        raise SystemExit(f"too few traced frames in group {group}")
    frames.sort(key=lambda f: f[by])
    size = len(frames) // 5
    parts = [frames[i * size:(i + 1) * size if i < 4 else len(frames)] for i in range(5)]
    print(f"{len(frames)} frames of {group}, in five groups by {by}")
    print("| Stage | " + " | ".join(f"{p[0][by]:.0f}-{p[-1][by]:.0f}" for p in parts)
          + " | Slope per 1000 |")
    print("| --- |" + " ---: |" * 6)
    xs = [f[by] for f in frames]
    mean_x = sum(xs) / len(xs)
    var_x = sum((x - mean_x) ** 2 for x in xs)
    for stage in STAGES:
        ys = [f[stage] for f in frames]
        mean_y = sum(ys) / len(ys)
        slope = sum((x - mean_x) * (y - mean_y) for x, y in zip(xs, ys)) / var_x if var_x else 0.0
        cells = [f"{sum(f[stage] for f in p) / len(p):.2f}" for p in parts]
        print(f"| {stage} | " + " | ".join(cells) + f" | {slope * 1000:.3f} |")


def gap_starts(rows):
    drawn = []
    for r in rows:
        if r.get("draws") == "1":
            v = numbers(r, ["loop_start_at_ms", "loop_cpu_ms"])
            if v:
                drawn.append(v)
    return [t0 for (t0, cpu), (t1, _) in zip(drawn, drawn[1:]) if t1 - t0 > 25.0 and cpu < 12.0]


def rayleigh(starts_by_trace, period):
    return sum(abs(sum(cmath.exp(2j * math.pi * t / period) for t in starts)) ** 2 / len(starts) - 1.0
               for starts in starts_by_trace)


def gap_rhythm(root, group):
    starts_by_trace = [s for _, rows in traces(root, group) for s in [gap_starts(rows)] if len(s) >= 3]
    if not starts_by_trace:
        raise SystemExit(f"no traces with three or more gaps in group {group}")
    print(f"{len(starts_by_trace)} traces, {sum(map(len, starts_by_trace))} gaps after light frames")
    powers = sorted(((rayleigh(starts_by_trace, p / 10), p / 10) for p in range(800, 11001, 5)),
                    reverse=True)
    shown = []
    print("| Period ms | Updates | Excess power |")
    print("| ---: | ---: | ---: |")
    for power, period in powers:
        if all(abs(period - s) > 8 for s in shown):
            shown.append(period)
            print(f"| {period:.1f} | {period / REFRESH_MS:.2f} | {power:.1f} |")
        if len(shown) >= 10:
            break


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    p = commands.add_parser("columns")
    p.add_argument("runs")
    p.add_argument("--match")
    for name in ("cost-model", "scene-size", "gap-rhythm"):
        p = commands.add_parser(name)
        p.add_argument("runs")
        p.add_argument("group")
        if name == "scene-size":
            p.add_argument("--by", default="geometry_source_draws")
    args = parser.parse_args()
    if args.command == "columns":
        columns(args.runs, args.match)
    elif args.command == "cost-model":
        cost_model(args.runs, args.group)
    elif args.command == "scene-size":
        scene_size(args.runs, args.group, args.by)
    else:
        gap_rhythm(args.runs, args.group)


if __name__ == "__main__":
    main()
