#!/usr/bin/env python3
"""Summarize Angular Scorched captures from match-live-capture.sh.

Seed 19 compares bare and planted hills, or flowering grass with and without
moss. Seed 455 compares the same plants
with and without re-rooting. Give a directory per run. Use a separate folder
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
WINDOWS = {
    19: {"combat": (4, 20), "aftermath": (32, 50)},
    455: {"combat": (4, 16), "rooting": (16, 26), "aftermath": (50, 60)},
}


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


def summarize_window(rows, phase, planted, seed=19):
    start, end = WINDOWS[seed][phase]
    samples = [(p, g, s) for p, g, s in rows if start * HZ <= p["tick"] <= end * HZ]
    if len(samples) < 5 or samples[-1][0]["tick"] - samples[0][0]["tick"] < (end - start - 4) * HZ:
        raise ValueError(f"incomplete {phase} capture")
    profiles, fields, status = zip(*samples)
    ticks = [p["tick"] for p in profiles]
    times = spans_between(profiles[0], profiles[-1])
    steps = ticks[-1] - ticks[0]
    recovering = "recovery" in fields[0]
    if times.get("grass_rooting", {}).get("calls", 0) != (steps if recovering else 0):
        raise ValueError(f"unexpected grass_rooting count in {phase}")
    for name in ("grass_motion", "grass_damage"):
        if times.get(name, {}).get("calls", 0) != (steps if planted else 0):
            raise ValueError(f"unexpected {name} count in {phase}")
    biology = ticks[-1] // HZ - ticks[0] // HZ if planted else 0
    for name in ("grass_biology", "grass_light"):
        if times.get(name, {}).get("calls", 0) != biology:
            raise ValueError(f"unexpected {name} count in {phase}")
    counts = [len(g.get("tissues", [])) for g in fields]
    if phase == "aftermath":
        result, dirt, damage, work = {
            19: (("55", "0", 9), (28, 213, 0, 0), (7, 12), "crush_work"),
            455: (("0", "0", 17), (20, 446, 0, 0), (26, 27), "projectile_work"),
        }[seed]
        if "moss" in fields[0]:
            damage = (9, 17)
        for p, g, s in samples:
            if (s["scorched_t1_hp"], s["scorched_t2_hp"], p["impacts"]) != result:
                raise ValueError("wrong seed, shape, controls or outcome")
            if (p["loose"], p["deposited"], p["rejected"], p["fragments"]) != dirt:
                raise ValueError("different terrain in the aftermath")
            if planted and (len(g["tissues"]) != 64 or not g["damage"][work]
                            or (g["hits"]["blast"], g["damage"]["failures"]) != damage):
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


def check_runner(rows, recovering):
    """Require the actual release and payment, even with a matching preset label."""
    landed = False
    site = {"second": 21, "parent": 35, "support": [1, 0], "cell": [123, 46], "root": [123, 45]}
    for p, g, _ in rows:
        paid = recovering and p["tick"] >= 21 * HZ
        if recovering:
            r = g["recovery"]
            if r["committed"] != int(paid) or r["last"] != (site if paid else None):
                raise ValueError("unexpected root purchase")
        if not 19 * HZ <= p["tick"] < 26 * HZ:
            continue
        runner = next((t for t in g["tissues"] if t["id"] == 35), None)
        if not runner or runner["role"] != "Runner" or runner["organism"] != 2:
            raise ValueError("lost runner 35")
        if paid:
            if runner["cell"] != site["cell"] or runner["support"] != site["support"]:
                raise ValueError("purchase did not attach runner 35")
        elif runner["support"] is not None or not runner["landed"]:
            raise ValueError("runner 35 should be loose on the ground")
        elif p["tick"] < 21 * HZ:
            landed = True
    if not landed:
        raise ValueError("missed the landing of runner 35")


def check_flowering(rows, mixed):
    """Seed 19. Verify the seedling and the surviving mat on both sides of its purchase."""
    stages = set()
    for p, g, _ in rows:
        second = p["tick"] // HZ
        if second >= 10 and not g["seeds"]["sprouted"]:
            raise ValueError("missing grass seedling")
        mats = [t for t in g["tissues"] if t["role"] == "Moss" and t["health"]]
        if not mixed:
            if mats:
                raise ValueError("unexpected moss in grass-only control")
            continue
        if g["moss"]["target"] != 3 or g["moss"]["skipped"]:
            raise ValueError("missing starter mat")
        if second < 23:
            continue
        grown = second >= 25
        expected = [[x, 46] for x in range(185, 188 + int(grown))]
        if (sorted(t["cell"] for t in mats) != expected
                or any(t["organism"] != 6 or t["support"] != [1, 0] for t in mats)):
            raise ValueError("wrong surviving moss patch")
        stages.add(grown)
    if mixed and len(stages) != 2:
        raise ValueError("missed the moss purchase")


def check_capture(mode, rows, seed=19):
    """The Pi preset is independent of the scenario's actual diagnostics."""
    if not rows or len({bool(g) for _, g, _ in rows}) != 1:
        raise ValueError("missing or inconsistent grass reports")
    if (len({s["scenario_revision"] for _, _, s in rows}) != 1
            or any(a[0]["tick"] > b[0]["tick"] for a, b in zip(rows, rows[1:]))):
        raise ValueError("round restarted inside the capture")
    modes = {("recovery" in g, "seeds" in g, "moss" in g) for _, g, _ in rows}
    if len(modes) != 1:
        raise ValueError("plant modes changed during capture")
    recovering, flowering, mixed = modes.pop()
    if flowering or mixed:
        if seed != 19 or not (recovering and flowering):
            raise ValueError("expected full grass lifecycle on seed 19")
        check_flowering(rows, mixed)
        expected = "scorched-mixed" if mixed else "scorched-grass-only"
    elif seed == 455:
        check_runner(rows, recovering)
        expected = "scorched-recover" if recovering else "scorched-established"
    elif recovering:
        raise ValueError("missing grass seed reports for seed 19")
    else:
        expected = "scorched-grass" if rows[-1][1] else "scorched-bare"
    if mode is None:
        return  # Desktop, with no KMS counters.
    if mode.get("preset") != expected:
        raise ValueError(f"expected Angular {expected} data")
    for _, _, status in rows:
        if mode["backend"] != "linuxkms-" + status["kms_renderer"]:
            raise ValueError("requested and actual renderers differ")
        if int(status["kms_flip_read_errors_total"]):
            raise ValueError("display completion read error")


def summarize(path, seed=19):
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
    check_capture(read_status(mode) if mode.exists() else None, rows, seed)
    _, field, status = rows[-1]
    result = {
        "path": path.name, "planted": bool(field),
        "viewport": [int(status[f"host_viewport_{key}"]) for key in ("width", "height")],
        "backend": status.get("kms_renderer"), "end_tick": rows[-1][0]["tick"],
        **{name: summarize_window(rows, name, bool(field), seed) for name in WINDOWS[seed]},
    }
    if "seeds" in field:
        result["moss"] = "moss" in field
    if seed == 455:
        result["recovery"] = "recovery" in field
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
    parser.add_argument("--seed", type=int, choices=WINDOWS, default=19)
    parser.add_argument("runs", nargs="+", type=Path)
    args = parser.parse_args()
    results = []
    for path in args.runs:
        try:
            results.append(summarize(path, args.seed))
        except (ValueError, KeyError, OSError) as error:
            parser.error(f"{path}: {error}")
    print(json.dumps(results, indent=2))
