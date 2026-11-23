#!/usr/bin/env python3
"""Stage 2 load test: 500 MB cat in pane 0 while pane 1 echoes input. Usage: stage2.py <repo> <scratch> <out>."""
import json, os, signal, statistics, subprocess, sys, time
from pathlib import Path

ROOT, SCRATCH, OUT = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
BIN = ROOT / "spikes/gui-gpui/target/release/stage2"
BIG = SCRATCH / "cat-500m.txt"
RUNS = 10


def summary(values):
    ordered = sorted(values)
    if not ordered:
        return None
    rank = max(1, (len(ordered) * 95 + 99) // 100)
    return {"n": len(ordered), "median": statistics.median(ordered), "p95": ordered[rank - 1],
            "min": ordered[0], "max": ordered[-1]}


def status_mib(pid, key):
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        if line.startswith(key + ":"):
            return int(line.split()[1]) / 1024
    return 0.0


def launch(pane0, probe, inputs):
    env = {**os.environ, "DT_SPIKE_CMD": "printf '$ '; exec cat", "DT_PANE0_CMD": pane0,
           "DT_PROBE_FILE": str(probe), "DT_SPIKE_AUTO_INPUT": str(inputs)}
    return subprocess.Popen([str(BIN)], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, start_new_session=True)


def stop(process):
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    process.wait()


def idle_memory():
    anon, rss = [], []
    for run in range(RUNS):
        probe = SCRATCH / f"s2-idle-{run}.jsonl"
        probe.unlink(missing_ok=True)
        process = launch("printf '$ '; exec cat", probe, 0)
        time.sleep(3)
        if process.poll() is not None or '"ready"' not in probe.read_text():
            stop(process)
            raise SystemExit("prototype exited or never became ready while idle")
        anon.append(status_mib(process.pid, "RssAnon"))
        rss.append(status_mib(process.pid, "VmRSS"))
        stop(process)
        probe.unlink(missing_ok=True)
    return {"rss_anon_mib": summary(anon), "vmrss_mib": summary(rss)}


def load():
    seconds, work, gaps, anon = [], [], [], []
    for run in range(RUNS):
        done = SCRATCH / f"s2-done-{run}"
        probe = SCRATCH / f"s2-cat-{run}.jsonl"
        done.unlink(missing_ok=True)
        probe.unlink(missing_ok=True)
        start = time.monotonic()
        process = launch(f"sleep 1; cat '{BIG}'; touch '{done}'; exec sleep 600", probe, 150)
        while not done.exists():
            if process.poll() is not None or time.monotonic() - start > 240:
                stop(process)
                raise SystemExit(f"run {run} did not finish")
            time.sleep(0.01)
        seconds.append(time.monotonic() - start - 1)
        time.sleep(0.5)
        anon.append(status_mib(process.pid, "RssAnon"))
        stop(process)
        events = [json.loads(line) for line in probe.read_text().splitlines()]
        work += [e["work_ns"] / 1e6 for e in events if "work_ns" in e]
        frames = [e["t_ns"] / 1e6 for e in events if e["event"] == "frame" and e["t_ns"] >= 1e9]
        gaps += [b - a for a, b in zip(frames, frames[1:])]
        probe.unlink()
        done.unlink()
    return {"cat_seconds": summary(seconds), "pane1_app_work_ms": summary(work), "frame_gap_ms": summary(gaps),
            "rss_anon_after_cat_mib": summary(anon)}


result = {"evidence": "measured", "machine": "linux reference, headless mutter",
          "scene": "tab bar and four live panes in a nested 2x2 split, 1280x800",
          "note": "App work is pane 1 input-to-echo plus the whole frame's render, layout and paint.",
          "idle_memory": idle_memory()}
time.sleep(2)
result["load"] = load()
OUT.write_text(json.dumps(result, indent=2) + "\n")
