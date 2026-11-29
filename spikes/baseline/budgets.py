#!/usr/bin/env python3
"""Linux budget series on top of phase1.py (docs/benchmarks/linux-2026-11-28.md). Run inside headless.sh.
Usage, from the repo root (release, bench-probe twin in target/probe and debug xtask built first):
  dbus-run-session -- spikes/baseline/headless.sh <scratch> python3 spikes/baseline/budgets.py . <scratch> start 10 <out.json>
  dbus-run-session -- spikes/baseline/headless.sh <scratch> python3 spikes/baseline/budgets.py . <scratch> idle 5 <out.json>
  HEADLESS_MONITOR=2560x1440 dbus-run-session -- spikes/baseline/headless.sh <scratch> \
    python3 spikes/baseline/budgets.py . <scratch> fast 5 <out.json>
start: cold start through xtask bench (needs 10 runs); idle: Anonymous and Private_Clean from
smaps_rollup, then idle CPU over 30 s; fast: latency (probe auto input) and 500 MB cat alternated
with Alacritty. Each series records the 1-minute load before and after it."""
import json, os, subprocess, sys, time
from pathlib import Path

repo, scratch, part, runs, out = str(Path(sys.argv[1]).resolve()), sys.argv[2], sys.argv[3], int(sys.argv[4]), Path(sys.argv[5])
sys.argv = ["phase1.py", "lib", repo, scratch]  # no mode: the import must not run a suite
sys.path.insert(0, str(Path(repo) / "spikes/baseline"))
import phase1  # noqa: E402

phase1.RUNS = runs
CFG = Path(scratch) / "cfg"
CFG.mkdir(parents=True, exist_ok=True)
# BUDGET_CONFIG_EXTRA appends TOML, for a run with modules switched (Task 8 of 2026-11-29).
(CFG / "config.toml").write_text("version = 2\n[terminal]\ncursor_blink = false\n"
                                 + os.environ.get("BUDGET_CONFIG_EXTRA", ""))
os.environ.update({"DUSKTERM_CONFIG_DIR": str(CFG), "SHELL": "/bin/sh"})
result = json.loads(out.read_text()) if out.exists() else {}


def load():
    return float(Path("/proc/loadavg").read_text().split()[0])


def series(name, fn):
    before = load()
    value = fn()
    result[name] = {"load_1m_before": before, "load_1m_after": load(), "value": value}
    out.write_text(json.dumps(result, indent=1))
    print(name, "done", flush=True)


def rollup(pid):
    fields = {}
    for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
        key, _, rest = line.partition(":")
        if key in ("Anonymous", "Private_Clean", "Private_Dirty", "Rss", "Pss"):
            fields[key] = int(rest.split()[0])
    return fields


def release():
    return subprocess.Popen([str(phase1.RELEASE_BIN)], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, start_new_session=True)


def idle_memory():
    samples = []
    for _ in range(runs):
        process = release()
        time.sleep(8)
        if not phase1.alive(process):
            raise SystemExit("duskterm died while idle")
        samples.append({**rollup(process.pid), "threads": len(os.listdir(f"/proc/{process.pid}/task"))})
        phase1.stop(process)
    return {"samples_kb": samples,
            "anonymous_kb": phase1.summary([s["Anonymous"] for s in samples]),
            "private_clean_kb": phase1.summary([s["Private_Clean"] for s in samples])}


def idle_cpu(seconds=30):
    values = []
    for _ in range(runs):
        process = release()
        time.sleep(5)
        first = Path(f"/proc/{process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        time.sleep(seconds)
        if not phase1.alive(process):
            raise SystemExit("duskterm died during idle CPU")
        last = Path(f"/proc/{process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        ticks = int(last[11]) + int(last[12]) - int(first[11]) - int(first[12])
        values.append({"ticks": ticks, "percent": ticks / phase1.CLK / seconds * 100})
        phase1.stop(process)
    return {"window_s": seconds, "samples": values, "percent": phase1.summary([v["percent"] for v in values])}


def latency():
    runs_ = [phase1.latency() for _ in range(runs)]
    work = [r["app_work_lower_bound_ms"]["p95"] for r in runs_]
    upper = [r["input_to_next_frame_upper_bound_ms"]["p95"] for r in runs_]
    return {"runs": runs_, "app_work_p95_per_run_ms": phase1.summary(work), "upper_p95_per_run_ms": phase1.summary(upper)}


def cat_alternated():
    phase1.fixtures()
    times = {"duskterm": [], "alacritty": []}
    for run in range(runs):
        for target in ("duskterm", "alacritty"):
            done = phase1.SCRATCH / f"alt-cat-{target}-{run}"
            done.unlink(missing_ok=True)
            process = phase1.launch(target, f"sleep 1; cat '{phase1.BIG}'; touch '{done}'; exec sleep 600")
            start = time.monotonic()
            phase1.wait_file(process, done, 300)
            times[target].append(time.monotonic() - start - 1)
            phase1.stop(process)
            done.unlink()
            print(target, run, f"{times[target][-1]:.2f}", flush=True)
    res = {t: phase1.summary(v) | {"all": v} for t, v in times.items()}
    res["ratio_of_medians"] = res["duskterm"]["median"] / res["alacritty"]["median"]
    return res


if part == "start":
    series("cold_start", phase1.cold_start)
elif part == "idle":
    series("idle_memory", idle_memory)
    series("idle_cpu", idle_cpu)
elif part == "fast":
    series("latency", latency)
    series("cat_500mb", cat_alternated)
