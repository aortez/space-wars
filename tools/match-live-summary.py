#!/usr/bin/env python3
"""Summarizes paired whole-match captures from a Picade (#194, #883).

Usage: match-live-summary.py RUNS_DIR [--json OUT]

RUNS_DIR holds one directory per run, as tools/match-live-capture.sh writes
them: cpu.txt, status-N.txt, trace-N.txt, status-final.txt, final.png and
simulation.txt. Prints markdown tables of the whole runs, of each part of the
match and of the match's final state, and compares every run's final picture
with the first run's. --json writes the full report as well, including
the atmosphere profile with SPACEWARS_AIR_PROFILE=1 and the optional plant
measurements from a plant-qualification build.

The frame rate and the refreshes without a new picture come from the frame
traces' flips. The CPU shares come from /proc: the UI thread is the process's
main thread and the worker is the match's simulation thread. The top
clock is the highest clock any run read.
"""
import argparse
import csv
import hashlib
import io
import json
import math
import statistics
from pathlib import Path

VBLANK_MS = 1000 / 60
BANDS = [
    (0, 9000, "under 9,000"),
    (9000, 18000, "9,000-18,000"),
    (18000, 27000, "18,000-27,000"),
    (27000, 35000, "27,000-35,000"),
    (35000, math.inf, "35,000 and later"),
]
# Fields that depend only on the match's state, read at the last update.
STATE_FIELDS = [
    "match_tick",
    "match_finish_reason",
    "match_owned_planets",
    "match_result",
    "mission_profile_last_tick",
    "mission_rapier_active_bodies_latest",
    "mission_rapier_sleeping_bodies_latest",
    "mission_rapier_candidate_pairs_latest",
    "mission_rapier_contact_pairs_latest",
    "mission_rapier_contacts_latest",
    "mission_rapier_ccd_substeps_latest",
    "mission_rapier_active_bodies_avg",
    "mission_rapier_contacts_avg",
    "mission_p1_bot_observations",
    "mission_p2_bot_observations",
    "mission_p1_full_survey_requests",
    "mission_p2_full_survey_requests",
    "host_scene_primitives",
]


def quantiles(values):
    values = sorted(values)
    if not values:
        return None

    def at(p):
        return values[max(0, math.ceil(p * len(values)) - 1)]

    return {
        "n": len(values),
        "mean": statistics.fmean(values),
        "p50": at(0.5),
        "p95": at(0.95),
        "p99": at(0.99),
        "max": values[-1],
        "min": values[0],
    }


def band_name(tick):
    for low, high, name in BANDS:
        if low <= tick < high:
            return name
    return BANDS[-1][2]


def read_status(path):
    fields = {}
    for line in path.read_text(errors="replace").splitlines():
        key, sep, value = line.partition("=")
        if sep and key and " " not in key:
            fields[key] = value
    return fields


def number(fields, key):
    try:
        return float(fields[key])
    except (KeyError, ValueError):
        return None


def read_cpu(path):
    samples = []
    for block in path.read_text().split("BEGIN ")[1:]:
        lines = block.splitlines()
        sample = {"index": int(lines[0]), "uptime": float(lines[1].split()[0]),
                  "cores": {}, "threads": {}, "names": {}}
        for line in lines[2:]:
            if line.startswith("cpu"):
                words = line.split()
                values = list(map(int, words[1:9]))
                sample["cores"][words[0]] = (sum(values), values[3] + values[4])
            elif line.startswith(("PROCESS ", "THREAD ")):
                kind, _, stat = line.partition(" ")
                if ")" not in stat:
                    continue
                tid = int(stat.split(" ", 1)[0])
                name = stat[stat.find("(") + 1:stat.rfind(")")]
                rest = stat[stat.rfind(")") + 2:].split()
                ticks = int(rest[11]) + int(rest[12])
                if kind == "PROCESS":
                    sample["pid"] = tid
                    sample["process"] = ticks
                    sample["rss_pages"] = int(rest[21])
                else:
                    sample["threads"][tid] = ticks
                    sample["names"][tid] = name
            elif line.startswith(("TEMP ", "FREQ ", "THROTTLED ", "UNDERVOLT ")):
                words = line.split()
                if len(words) == 2:
                    sample[words[0].lower()] = int(words[1], 0)
        samples.append(sample)
    return samples


def cpu_intervals(samples):
    intervals = []
    for a, b in zip(samples, samples[1:]):
        if "process" not in a or "process" not in b or a.get("pid") != b.get("pid"):
            continue
        cores = len(b["cores"]) - 1
        ticks = (b["cores"]["cpu"][0] - a["cores"]["cpu"][0]) / cores
        if ticks <= 0:
            continue

        def share(tids):
            return 100 * sum(b["threads"][t] - a["threads"].get(t, b["threads"][t]) for t in tids) / ticks

        pid = b["pid"]
        workers = [t for t, name in b["names"].items() if name.startswith("match-simul")]
        others = [t for t in b["threads"] if t != pid and t not in workers]
        busy = 100 * (1 - (b["cores"]["cpu"][1] - a["cores"]["cpu"][1]) / (b["cores"]["cpu"][0] - a["cores"]["cpu"][0]))
        intervals.append({
            "index": b["index"],
            "start": a["uptime"],
            "end": b["uptime"],
            "weight": ticks,
            "process_pct": 100 * (b["process"] - a["process"]) / ticks,
            "ui_pct": share([pid]),
            "worker_pct": share(workers) if workers else 0.0,
            "other_threads_pct": share(others),
            "pi_busy_pct": busy,
            "temp_c": b.get("temp", 0) / 1000,
            "freq_khz": b.get("freq"),
            "throttled": b.get("throttled"),
            "undervolt": b.get("undervolt", -1),
        })
    return intervals


def trace_rows(path):
    text = path.read_text(errors="replace")
    start = text.find("loop,marker,")
    if start < 0:
        return None
    rows = list(csv.DictReader(io.StringIO(text[start:])))
    return [r for r in rows if r.get("loop", "").isdigit() and r.get("marker") == "1"]


def flip_intervals(rows):
    """(milliseconds, vblanks) between consecutive completed flips.

    The kernel's vblank sequence counts the refreshes between two flips; the
    interval's length stands in when a row has no sequence.
    """
    events = [(float(r["flip_kernel_us"]), int(r["flip_sequence"]) if r.get("flip_sequence") else None)
              for r in rows if r.get("flip_kernel_us")]
    result = []
    for (ta, sa), (tb, sb) in zip(events, events[1:]):
        if tb <= ta:
            continue
        interval = (tb - ta) / 1000
        if sa is not None and sb is not None:
            vblanks = (sb - sa) % 2**32
        else:
            vblanks = max(1, round(interval / VBLANK_MS))
        result.append((interval, vblanks))
    return result


def flip_summary(flips):
    if not flips:
        return None
    intervals = [ms for ms, _ in flips]
    vblanks = [count for _, count in flips]
    return {
        "intervals": len(flips),
        "ms": quantiles(intervals),
        "on_next_vblank_share": sum(count == 1 for count in vblanks) / len(flips),
        "over_25ms": sum(x > 25 for x in intervals),
        "over_50ms": sum(x > 50 for x in intervals),
        "over_100ms": sum(x > 100 for x in intervals),
        "vblanks": sum(vblanks),
        "vblanks_without_new_picture": sum(max(0, count - 1) for count in vblanks),
        "longest_vblanks": max(vblanks),
    }


def atmosphere_profile(statuses):
    """Keep rolling-window maxima distinct from the p95 of a whole match."""
    rows = [s for _, s in sorted(statuses.items())
            if "air_bodies" in s and s.get("game_over") == "false"
            and (number(s, "match_tick") or 0) >= 120]
    if not rows:
        return None

    def readings(key):
        return [v for row in rows if (v := number(row, key)) is not None]

    def per_frame(key):
        # Draw totals span the process. Both endpoints must belong to
        # the same run and cover the same set of submitted frames.
        pairs = [(number(s, "frames_total"), number(s, key)) for s in rows]
        if any(None in pair for pair in pairs):
            return None
        frames = pairs[-1][0] - pairs[0][0]
        elapsed = pairs[-1][1] - pairs[0][1]
        return elapsed / frames / 1e6 if frames > 0 and elapsed >= 0 else None

    peaks = ("host_interval_p95_ms", "host_callback_p95_ms", "mission_total_p95_ms",
             "mission_bots_p95_ms", "mission_air_drag_p95_ms", "mission_air_sampling_p95_ms",
             "mission_air_projection_p95_ms", "mission_air_impulse_p95_ms",
             "mission_air_rejected", "air_bodies", "air_debris", "air_loose_cells",
             "air_fragments", "air_removed_cells", "air_deposited_cells",
             "match_worker_dropped_backlogs")
    return {
        "samples": len(rows),
        "setting": rows[0].get("match_atmospheres"),
        "profiles": rows[0].get("planet_atmospheres"),
        "wind": rows[0].get("match_wind"),
        "storms": rows[0].get("match_storms"),
        "planet_wind_m_s": rows[0].get("planet_wind_m_s"),
        "seed": rows[0].get("match_seed"),
        "renderer": rows[0].get("kms_renderer"),
        "median": {k: statistics.median(v) if (v := readings(k)) else None for k in ("fps", "ups")},
        "peak": {k: max(readings(k), default=None) for k in peaks},
        "bands_ms_per_frame": per_frame("air_bands_ns"),
        "raster_ms_per_frame": per_frame("air_raster_ns"),
    }


def plant_profile(statuses):
    """Lifetime counters from one fresh round. Never sum overlapping polls."""
    rows = [s for _, s in sorted(statuses.items()) if "match_plants" in s]
    if not rows:
        return None
    first = rows[0]
    ticks = [number(row, "match_tick") for row in rows]
    if (None in ticks or ticks != sorted(ticks)
            or any(row.get(key) != first.get(key) for row in rows
                   for key in ("match_seed", "match_plants", "plant_hash"))):
        raise ValueError("plant profile requires a single round")
    last = rows[-1]

    def mean_us(timer, count):
        ns = number(last, timer)
        n = number(last, count)
        return ns / n / 1000 if n and ns is not None else None

    keys = ("plant_moss_cells", "plant_moss_attached", "plant_moss_neighbors", "plant_failures",
            "plant_tissues", "plant_clippings", "plant_detached", "plant_severed",
            "plant_crushed", "plant_retired", "plant_rejected_growth",
            "plant_rejected_contacts", "plant_rejected_rays", "plant_rejected_batches",
            "plant_stale_support", "plant_peak_step_ns", "plant_peak_light_ns",
            "plant_peak_samples", "plant_peak_colliders", "plant_peak_footprints",
            "air_fragments", "air_loose_cells", "air_removed_cells")
    return {
        "seed": first.get("match_seed"),
        "setting": first["match_plants"],
        "moss_patches": number(first, "plant_moss_patches"),
        "grass_patches": number(first, "plant_patches"),
        "plant_hash": first.get("plant_hash"),
        "ticks": ticks[-1],
        "steps": number(last, "plant_steps"),
        "batches": number(last, "plant_batches"),
        "peak": {key: max((v for row in rows if (v := number(row, key)) is not None),
                          default=None) for key in keys},
        "us_per_step": {key: mean_us(f"plant_{key}_ns", "plant_steps")
                        for key in ("track", "prepare", "advance")},
        # Light is nested in advance. Drawing runs separately on each view.
        "us_per_light_batch": mean_us("plant_light_ns", "plant_batches"),
        "us_per_draw": mean_us("plant_draw_ns", "plant_draw_calls"),
    }


def run(path):
    statuses = {}
    for file in path.glob("status-*.txt"):
        suffix = file.stem.removeprefix("status-")
        if suffix.isdigit():
            statuses[int(suffix)] = read_status(file)
    samples = read_cpu(path / "cpu.txt")
    uptime = {s["index"]: s["uptime"] for s in samples}
    final = read_status(path / "status-final.txt") if (path / "status-final.txt").exists() else {}
    ticks = {i: number(s, "match_tick") for i, s in statuses.items() if number(s, "match_tick") is not None}

    # Game speed and rates between consecutive samples.
    steps = []
    order = sorted(i for i in ticks if i in uptime)
    for a, b in zip(order, order[1:]):
        wall = uptime[b] - uptime[a]
        if wall <= 0:
            continue
        sa, sb = statuses[a], statuses[b]
        step = {"index": b, "tick": ticks[b], "wall": wall,
                "game_speed": (ticks[b] - ticks[a]) / 60 / wall}
        for key in ("frames_total", "updates_total"):
            if number(sa, key) is not None and number(sb, key) is not None:
                step[key.split("_")[0] + "_per_second"] = (number(sb, key) - number(sa, key)) / wall
        steps.append(step)

    cpu = cpu_intervals(samples)
    traces = []
    for file in path.glob("trace-*.txt"):
        suffix = file.stem.removeprefix("trace-")
        if not suffix.isdigit():
            continue
        rows = trace_rows(file)
        if not rows:
            continue
        index = int(suffix)
        traces.append({"index": index, "tick": ticks.get(index), "flips": flip_intervals(rows),
                       "loop_ms": [float(r["loop_wall_ms"]) for r in rows if r.get("loop_wall_ms")],
                       "render_ms": [float(r["render_wall_ms"]) for r in rows if r.get("render_wall_ms")]})
    traces.sort(key=lambda t: t["index"])

    status_keys = ["fps", "ups", "host_updates_per_callback", "mission_total_avg_ms",
                   "mission_total_p95_ms", "mission_total_max_ms", "mission_world_physics_avg_ms",
                   "mission_world_lifecycle_avg_ms", "mission_rapier_ccd_avg_ms",
                   "host_step_avg_ms", "host_scene_avg_ms", "host_prepare_avg_ms",
                   "host_callback_avg_ms", "host_interval_avg_ms", "kms_loop_wall_avg_ms",
                   "kms_render_wall_avg_ms", "kms_flip_wait_wall_avg_ms", "host_scene_primitives",
                   "mission_rapier_active_bodies_avg", "mission_rapier_contacts_avg"]

    def band_summary(name):
        in_band = [i for i in statuses if i in ticks and band_name(ticks[i]) == name]
        if not in_band:
            return None
        result = {"samples": len(in_band),
                  "ticks": [min(ticks[i] for i in in_band), max(ticks[i] for i in in_band)]}
        for key in status_keys:
            values = [number(statuses[i], key) for i in in_band]
            values = [v for v in values if v is not None]
            if values:
                result[key] = statistics.median(values)
        speed = [s["game_speed"] for s in steps if band_name(s["tick"]) == name]
        if speed:
            result["game_speed"] = sum(s["game_speed"] * s["wall"] for s in steps if band_name(s["tick"]) == name) / sum(s["wall"] for s in steps if band_name(s["tick"]) == name)
        for key in ("frames_per_second", "updates_per_second"):
            chosen = [s for s in steps if band_name(s["tick"]) == name and key in s]
            if chosen:
                result[key] = sum(s[key] * s["wall"] for s in chosen) / sum(s["wall"] for s in chosen)
        chosen = [c for c in cpu if c["index"] in ticks and band_name(ticks[c["index"]]) == name]
        if chosen:
            weight = sum(c["weight"] for c in chosen)
            for key in ("process_pct", "ui_pct", "worker_pct", "other_threads_pct", "pi_busy_pct"):
                result[key] = sum(c[key] * c["weight"] for c in chosen) / weight
            result["ui_ge95_intervals"] = sum(c["ui_pct"] >= 95 for c in chosen)
            result["cpu_intervals"] = len(chosen)
        flips = [x for t in traces if t["tick"] is not None and band_name(t["tick"]) == name for x in t["flips"]]
        result["flips"] = flip_summary(flips)
        return result

    all_flips = [x for t in traces for x in t["flips"]]
    weight = sum(c["weight"] for c in cpu) or 1
    worst_trace = max(traces, key=lambda t: quantiles([ms for ms, _ in t["flips"]])["p95"] if t["flips"] else 0,
                      default=None)
    png = path / "final.png"
    return {
        "name": path.name,
        "mode": (path / "simulation.txt").read_text().strip() if (path / "simulation.txt").exists() else None,
        "worker_reported": sorted({s.get("match_simulation_worker", "absent") for s in statuses.values()}),
        "dropped_backlogs": number(final, "match_worker_dropped_backlogs"),
        "binary": (path / "binary.sha256").read_text().split()[0] if (path / "binary.sha256").exists() else None,
        "game_over": (path / "end.txt").read_text().strip() if (path / "end.txt").exists() else None,
        "errors": (path / "errors.txt").read_text().strip() if (path / "errors.txt").exists() else "",
        "samples": len(statuses),
        "wall_seconds": samples[-1]["uptime"] - samples[0]["uptime"] if samples else None,
        "ticks": [min(ticks.values()), max(ticks.values())] if ticks else None,
        "game_speed": (sum(s["game_speed"] * s["wall"] for s in steps) / sum(s["wall"] for s in steps)) if steps else None,
        **{key: (sum(s[key] * s["wall"] for s in steps if key in s) / sum(s["wall"] for s in steps if key in s))
           if any(key in s for s in steps) else None
           for key in ("frames_per_second", "updates_per_second")},
        "cpu": {key: sum(c[key] * c["weight"] for c in cpu) / weight
                for key in ("process_pct", "ui_pct", "worker_pct", "other_threads_pct", "pi_busy_pct")},
        "ui_ge95_intervals": sum(c["ui_pct"] >= 95 for c in cpu),
        "cpu_intervals": len(cpu),
        "peak_rss_pages": max((s["rss_pages"] for s in samples if "rss_pages" in s), default=None),
        "temperature_c": quantiles([c["temp_c"] for c in cpu]),
        "freq_khz": sorted({c["freq_khz"] for c in cpu if c["freq_khz"]}),
        "freq_readings_khz": [s["freq"] for s in samples if s.get("freq")],
        "throttled_bits": (hex(_or(c["throttled"] for c in cpu))
                           if any(c["throttled"] is not None for c in cpu) else "not recorded"),
        "undervolt_readings": sorted({c["undervolt"] for c in cpu}),
        "threads": sorted({n for s in samples for n in s["names"].values()}),
        "flips": flip_summary(all_flips),
        "traces": len(traces),
        "worst_trace": None if worst_trace is None else {
            "index": worst_trace["index"], "tick": worst_trace["tick"],
            "flips": flip_summary(worst_trace["flips"])},
        "bands": {name: band_summary(name) for _, _, name in BANDS},
        "atmosphere": atmosphere_profile(statuses),
        "plants": plant_profile(statuses),
        "state": {key: final.get(key) for key in STATE_FIELDS},
        "final_png_sha256": hashlib.sha256(png.read_bytes()).hexdigest() if png.exists() else None,
    }


def _or(values):
    result = 0
    for value in values:
        if value is not None:
            result |= value
    return result


def image_difference(a, b):
    """Bounding box and pixel count where two screenshots differ."""
    from PIL import Image, ImageChops
    first, second = Image.open(a).convert("RGB"), Image.open(b).convert("RGB")
    if first.size != second.size:
        return {"size": [first.size, second.size]}
    difference = ImageChops.difference(first, second)
    box = difference.getbbox()
    pixels = (difference.get_flattened_data() if hasattr(difference, "get_flattened_data")
              else difference.getdata())
    changed = sum(1 for pixel in pixels if pixel != (0, 0, 0))
    return {"box": box, "pixels": changed, "of": first.size[0] * first.size[1]}


def fmt(value, digits=1, scale=1.0, suffix=""):
    if value is None:
        return "-"
    return f"{value * scale:.{digits}f}{suffix}"


def print_tables(runs, against, comparisons):
    print("## Whole runs\n")
    print("| Run | Mode | Wall s | Ticks | Game speed | Frames/s | Flips on next refresh "
          "| Refreshes without a new picture | Flip p95 / p99 / max ms | UI thread | Worker "
          "| Process | Pi busy | At top clock | Temp C | Dropped backlogs |")
    print("| --- | --- |" + " ---: |" * 14)
    for r in runs:
        flips = r["flips"] or {}
        ms = flips.get("ms") or {}
        temperature = r["temperature_c"] or {}
        ticks = f"{r['ticks'][1]:.0f}" if r["ticks"] else "-"
        print(
            f"| {r['name']} | {r['mode']} | {fmt(r['wall_seconds'], 0)} | {ticks} | "
            f"{fmt(r['game_speed'], 3)} | {fmt(r.get('frames_per_second'))} | "
            f"{fmt(flips.get('on_next_vblank_share'), 1, 100, '%')} | "
            f"{flips.get('vblanks_without_new_picture', '-')} of {flips.get('vblanks', '-')} | "
            f"{fmt(ms.get('p95'))} / {fmt(ms.get('p99'))} / {fmt(ms.get('max'))} | "
            f"{fmt(r['cpu']['ui_pct'], 0, 1, '%')} | {fmt(r['cpu']['worker_pct'], 0, 1, '%')} | "
            f"{fmt(r['cpu']['process_pct'], 0, 1, '%')} | {fmt(r['cpu']['pi_busy_pct'], 0, 1, '%')} | "
            f"{fmt(r.get('top_clock_share'), 0, 100, '%')} | "
            f"{fmt(temperature.get('min'))}-{fmt(temperature.get('max'))} | "
            f"{fmt(r['dropped_backlogs'], 0)} |"
        )

    bands = list(runs[0]["bands"]) if runs else []
    print("\n## By match ticks\n")
    print("| Ticks | Run | Frames/s (counter) | Updates/s | Game speed | Flips on next refresh "
          "| Without a new picture | Flip p95 / max ms | One update mean / max ms | Render ms "
          "| Prepare ms | UI thread | Worker | Primitives |")
    print("| --- | --- |" + " ---: |" * 12)
    for band in bands:
        for r in runs:
            b = r["bands"].get(band)
            if not b:
                continue
            flips = b.get("flips") or {}
            ms = flips.get("ms") or {}
            share = None if not flips else flips["vblanks_without_new_picture"] / flips["vblanks"]
            print(
                f"| {band} | {r['name']} | {fmt(b.get('frames_per_second'))} | "
                f"{fmt(b.get('updates_per_second'))} | {fmt(b.get('game_speed'), 3)} | "
                f"{fmt(flips.get('on_next_vblank_share'), 1, 100, '%')} | {fmt(share, 1, 100, '%')} | "
                f"{fmt(ms.get('p95'))} / {fmt(ms.get('max'))} | "
                f"{fmt(b.get('mission_total_avg_ms'))} / {fmt(b.get('mission_total_max_ms'))} | "
                f"{fmt(b.get('kms_render_wall_avg_ms'))} | {fmt(b.get('host_prepare_avg_ms'))} | "
                f"{fmt(b.get('ui_pct'), 0, 1, '%')} | {fmt(b.get('worker_pct'), 0, 1, '%')} | "
                f"{fmt(b.get('host_scene_primitives'), 0)} |"
            )

    print("\n## Final state\n")
    keys = list(runs[0]["state"]) if runs else []
    print("| Field | " + " | ".join(r["name"] for r in runs) + " |")
    print("| --- |" + " --- |" * len(runs))
    for key in keys:
        values = [str(r["state"].get(key)) for r in runs]
        mark = "" if len(set(values)) == 1 else " (differs)"
        print(f"| {key}{mark} | " + " | ".join(values) + " |")
    print("| final.png sha256 | " + " | ".join((r["final_png_sha256"] or "-")[:12] for r in runs) + " |")
    for name, difference in comparisons.items():
        print(f"\nFinal picture of {name} against {against}: {json.dumps(difference)}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("runs", type=Path)
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    runs = [run(p) for p in sorted(args.runs.iterdir()) if (p / "cpu.txt").exists()]
    top = max((max(r["freq_readings_khz"]) for r in runs if r["freq_readings_khz"]), default=None)
    for r in runs:
        readings = r.pop("freq_readings_khz")
        r["top_clock_khz"] = top
        r["top_clock_share"] = (sum(f == top for f in readings) / len(readings)) if readings else None
    pngs = [args.runs / r["name"] / "final.png" for r in runs]
    comparisons = {}
    if pngs and pngs[0].exists():
        for r, png in zip(runs[1:], pngs[1:]):
            if png.exists():
                comparisons[r["name"]] = image_difference(pngs[0], png)
    against = runs[0]["name"] if runs else "none"
    if args.json:
        report = {"runs": runs, "final_picture_against_" + against: comparisons}
        args.json.write_text(json.dumps(report, indent=2, default=str) + "\n")
    print_tables(runs, against, comparisons)


if __name__ == "__main__":
    main()
