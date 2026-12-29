#!/usr/bin/env python3
"""Summarize seed 19 Angular Scorched captures from match-live-capture.sh.

Give a directory per run. Output is JSON on stdout. Use a separate folder
outside the repository for status logs and reports. All spans are inclusive.
"""

import argparse
import json
from pathlib import Path
import runpy

# Use the same CPU parser and kernel flip accounting as the match reports.
match = runpy.run_path(str(Path(__file__).with_name("match-live-summary.py")))
read_status = match["read_status"]
quantiles = match["quantiles"]
HZ = 60
WINDOWS = {"combat": (4, 20), "aftermath": (32, 50)}


def spans_between(first, last):
    """Difference cumulative counters, never the lifetime high-water marks."""
    steps = last["tick"] - first["tick"]
    if steps <= 0:
        raise ValueError("no simulation progress")
    result = {}
    for name, after in last["spans"].items():
        before = first["spans"].get(name, {})
        calls = after["calls"] - before.get("calls", 0)
        elapsed = after["total_ms"] - before.get("total_ms", 0)
        if calls < 0 or elapsed < 0:
            raise ValueError(f"{name} restarted inside the sample")
        if calls:
            result[name] = {"calls": calls, "ms_per_tick": elapsed / steps,
                            "ms_per_call": elapsed / calls}
    for key in ("update", "world_step"):
        if result.get(key, {}).get("calls") != steps:
            raise ValueError(f"expected exactly one {key} per simulation tick")
    return result


def summarize_window(rows, phase, planted):
    start, end = WINDOWS[phase]
    samples = [(p, g, s) for p, g, s in rows if start * HZ <= p["tick"] <= end * HZ]
    if len(samples) < 5 or samples[-1][0]["tick"] - samples[0][0]["tick"] < (end - start - 4) * HZ:
        raise ValueError(f"incomplete {phase} capture")
    profiles, fields, status = zip(*samples)
    ticks = [p["tick"] for p in profiles]
    times = spans_between(profiles[0], profiles[-1])
    steps = ticks[-1] - ticks[0]
    for name in ("grass_motion", "grass_damage"):
        if times.get(name, {}).get("calls", 0) != (steps if planted else 0):
            raise ValueError(f"unexpected {name} count in {phase}")
    biology = ticks[-1] // HZ - ticks[0] // HZ if planted else 0
    for name in ("grass_biology", "grass_light"):
        if times.get(name, {}).get("calls", 0) != biology:
            raise ValueError(f"unexpected {name} count in {phase}")
    counts = [len(g.get("tissues", [])) for g in fields]
    if phase == "aftermath":
        for p, g, s in samples:
            if (s["scorched_t1_hp"], s["scorched_t2_hp"], p["impacts"]) != ("55", "0", 9):
                raise ValueError("wrong seed, shape, controls or outcome")
            if (p["loose"], p["deposited"], p["rejected"], p["fragments"]) != (28, 213, 0, 0):
                raise ValueError("different terrain in the aftermath")
            if planted and (len(g["tissues"]) != 64 or g["hits"]["blast"] != 7
                            or g["damage"]["failures"] != 12 or not g["damage"]["crush_work"]):
                raise ValueError("missing damaged capped aftermath")

    def measurements(key):
        return quantiles(float(s[key]) for s in status if key in s and s[key] != "--")

    rates = {key: measurements(key) for key in (
        "fps", "ups", "host_interval_p95_ms", "host_interval_max_ms", "host_step_avg_ms",
        "host_step_p95_ms", "host_step_max_ms", "host_updates_per_callback",
        "host_scene_avg_ms", "host_prepare_avg_ms", "host_callback_avg_ms",
        "kms_render_cpu_avg_ms", "kms_render_wall_avg_ms", "kms_flip_wait_wall_avg_ms")}
    rates["completed_flips_per_second"] = quantiles(
        1000 * int(s["kms_flip_completions_window"]) / float(s["kms_window_wall_ms"])
        for s in status if float(s.get("kms_window_wall_ms", 0)) > 0)
    return {
        "samples": len(samples), "ticks": [ticks[0], ticks[-1]], "timings": times,
        "windows": rates, "tissues": [min(counts), max(counts)],
        "peak": {k: max(p[k] for p in profiles) for k in
                 ("bodies", "colliders", "fragments", "loose", "deposited", "rejected")},
    }


def check_capture(mode, rows):
    """The Pi preset is independent of the scenario's actual diagnostics."""
    if not rows or len({bool(g) for _, g, _ in rows}) != 1:
        raise ValueError("missing or inconsistent grass reports")
    if (len({s["scenario_revision"] for _, _, s in rows}) != 1
            or any(a[0]["tick"] > b[0]["tick"] for a, b in zip(rows, rows[1:]))):
        raise ValueError("round restarted inside the capture")
    if mode is None:
        return  # Desktop, with no KMS counters.
    expected = "scorched-grass" if rows[-1][1] else "scorched-bare"
    if mode.get("preset") != expected:
        raise ValueError(f"expected Angular {expected} data")
    for _, _, status in rows:
        if mode["backend"] != "linuxkms-" + status["kms_renderer"]:
            raise ValueError("requested and actual renderers differ")
        if int(status["kms_flip_read_errors_total"]):
            raise ValueError("display completion read error")


def summarize(path):
    if (path / "errors.txt").exists():
        raise ValueError(f"{path} contains capture errors")
    files = sorted((int(p.stem[7:]), p) for p in path.glob("status-*.txt")
                   if p.stem[7:].isdigit())
    rows = []
    for _, file in files:
        s = read_status(file)
        if s.get("scenario") != "scorched-earth" or s.get("paused") != "false":
            raise ValueError(f"not an active duel in {file}")
        p = json.loads(s["scorched_profile"])
        g = json.loads(s.get("scorched_grass", "{}"))
        if g and (g["tick"] != p["tick"] // HZ or g["refused"]
                  or g["damage"]["rejected_contacts"] or g["damage"]["rejected_rays"]):
            raise ValueError(f"missing plant work in {file}")
        rows.append((p, g, s))
    mode = path / "capture-mode.txt"
    check_capture(read_status(mode) if mode.exists() else None, rows)
    _, field, status = rows[-1]
    result = {
        "path": path.name, "planted": bool(field),
        "viewport": [int(status[f"host_viewport_{key}"]) for key in ("width", "height")],
        "backend": status.get("kms_renderer"), "end_tick": rows[-1][0]["tick"],
        **{name: summarize_window(rows, name, bool(field)) for name in WINDOWS},
    }
    if (path / "cpu.txt").exists():
        samples = match["read_cpu"](path / "cpu.txt")
        if len({s["pid"] for s in samples}) != 1:
            raise ValueError("client changed during capture")
        result["seconds"] = samples[-1]["uptime"] - samples[0]["uptime"]
        for key in ("temp", "freq", "undervolt", "rss_pages"):
            values = [s[key] for s in samples if key in s]
            if values:
                result[key] = [values[0], min(values), max(values), values[-1]]
    # Never bridge a pause in tracing by differencing two separate trace files.
    flips = []
    for file in path.glob("trace-*.txt"):
        if file.stem[6:].isdigit():
            flips.extend(match["flip_intervals"](match["trace_rows"](file) or []))
    result["trace"] = match["flip_summary"](flips)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", nargs="+", type=Path)
    args = parser.parse_args()
    results = []
    for path in args.runs:
        try:
            results.append(summarize(path))
        except (ValueError, KeyError, OSError) as error:
            parser.error(f"{path}: {error}")
    print(json.dumps(results, indent=2))
