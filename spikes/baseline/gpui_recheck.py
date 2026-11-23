#!/usr/bin/env python3
"""Rechecks GPUI latency and responsiveness. Usage: gpui_recheck.py <repo> <scratch> <output.json>."""
import json, os, signal, statistics, subprocess, sys, time
from pathlib import Path

ROOT, SCRATCH, OUT = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
GPUI = ROOT / "spikes/gui-gpui/target/release/spike-gpui"
XTASK = ROOT / "target/debug/xtask"
BIG = SCRATCH / "cat-500m.txt"
RUNS = 10


def summary(values):
    ordered = sorted(values)
    if not ordered:
        return None
    rank = max(1, (len(ordered) * 95 + 99) // 100)
    return {"n": len(ordered), "median": statistics.median(ordered), "p95": ordered[rank - 1],
            "min": ordered[0], "max": ordered[-1]}


def launch(script, probe, inputs):
    env = {**os.environ, "DT_SPIKE_CMD": script, "DT_PROBE_FILE": str(probe), "DT_SPIKE_AUTO_INPUT": str(inputs)}
    return subprocess.Popen([str(GPUI)], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, start_new_session=True)


def stop(process):
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    process.wait()


def analyze(path):
    events = [json.loads(line) for line in Path(path).read_text().splitlines()]
    pending, raw = [], []
    work = [e["work_ns"] / 1e6 for e in events if "work_ns" in e]
    frames = [e["t_ns"] / 1e6 for e in events if e["event"] == "frame"]
    for event in events:
        if event["event"] == "input":
            pending.append(event["t_ns"])
        elif event["event"] == "frame":
            raw += [(event["t_ns"] - t) / 1e6 for t in pending]
            pending = []
    return raw, work, frames


def idle_latency():
    probe = SCRATCH / "recheck-idle.jsonl"
    probe.unlink(missing_ok=True)
    process = launch("printf '$ '; exec cat", probe, 200)
    time.sleep(9)
    alive = process.poll() is None
    stop(process)
    if not alive:
        raise SystemExit("GPUI crashed during the latency run")
    raw, work, _ = analyze(probe)
    probe.unlink()
    return {"alive": alive, "input_to_frame_including_vsync_ms": summary(raw), "app_work_excluding_vsync_ms": summary(work)}


def under_load():
    seconds, raw_all, gaps = [], [], []
    for run in range(RUNS):
        done = SCRATCH / f"recheck-done-{run}"
        probe = SCRATCH / f"recheck-cat-{run}.jsonl"
        done.unlink(missing_ok=True)
        probe.unlink(missing_ok=True)
        start = time.monotonic()
        process = launch(f"sleep 1; cat '{BIG}'; touch '{done}'; exec sleep 600", probe, 150)
        while not done.exists():
            if process.poll() is not None or time.monotonic() - start > 180:
                stop(process)
                raise SystemExit(f"run {run} did not finish")
            time.sleep(0.01)
        finished = time.monotonic()
        seconds.append(finished - start - 1)
        stop(process)
        raw, _, frames = analyze(probe)
        raw_all += raw
        loaded = [f for f in frames if f >= 1000]
        gaps += [b - a for a, b in zip(loaded, loaded[1:])]
        probe.unlink()
        done.unlink()
    return {"cat_seconds": summary(seconds), "input_to_frame_during_cat_ms": summary(raw_all),
            "frame_gap_during_cat_ms": summary(gaps)}


def memory():
    out = SCRATCH / "recheck-memory.json"
    command = f"DT_SPIKE_CMD=\"printf '$ '; exec sleep 600\" exec {GPUI}"
    subprocess.run([str(XTASK), "bench", "--target", "gpui", "--cmd", command, "--runs", str(RUNS), "--out", str(out)],
                   cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
    report = json.loads(out.read_text())
    return {key: report[key] for key in ("startup_ms", "rss_kib", "rss_anon_kib", "rss_file_kib", "pss_kib", "gpu_kib")}


result = {"evidence": "measured", "machine": "linux reference", "target": "gpui 0.2.2 with per-frame wake coalescing",
          "note": "App work is input-to-PTY-echo plus paint. It excludes waiting for the next frame callback.",
          "idle_latency": idle_latency()}
time.sleep(3)
result["memory_startup"] = memory()
result["under_load"] = under_load()
OUT.write_text(json.dumps(result, indent=2) + "\n")
