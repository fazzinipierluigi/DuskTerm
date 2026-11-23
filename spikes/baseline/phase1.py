#!/usr/bin/env python3
"""Phase 1 benchmarks. Usage: phase1.py desktop|headless|scale|merge <repo> <scratch>."""
import json, os, random, signal, statistics, subprocess, sys, time
from pathlib import Path

MODE, ROOT, SCRATCH = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
PROBE_BIN = ROOT / "target/probe/release/duskterm"
RELEASE_BIN = ROOT / "target/release/duskterm"
ALACRITTY = ROOT / ".tools/bin/alacritty"
ALAC_CONFIG = ROOT / "spikes/baseline/alacritty.toml"
XTASK = ROOT / "target/debug/xtask"
BIG = SCRATCH / "cat-500m.txt"
FIXTURE = SCRATCH / "fixture-10k-200.txt"
RUNS = 10
CLK = os.sysconf("SC_CLK_TCK")


def summary(values):
    ordered = sorted(values)
    if not ordered:
        raise SystemExit("no samples")
    rank = max(1, (len(ordered) * 95 + 99) // 100)
    return {"n": len(ordered), "median": statistics.median(ordered), "p95": ordered[rank - 1],
            "min": ordered[0], "max": ordered[-1]}


def private_mib(pid):
    total = 0
    for line in Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
        if line.startswith(("Private_Clean:", "Private_Dirty:")):
            total += int(line.split()[1])
    return total / 1024


def alive(process):
    if process.poll() is not None:
        return False
    state = Path(f"/proc/{process.pid}/stat").read_text().rsplit(")", 1)[1].split()[0]
    return state not in ("Z", "X")


def launch(target, script, extra=None):
    if target == "duskterm":
        argv = [str(PROBE_BIN), "-e", "sh", "-c", script]
        env = {"DT_PROBE_WINDOW": "1960x1000"}
    else:
        argv = [str(ALACRITTY), "--config-file", str(ALAC_CONFIG), "-o", "font.size=12", "-o", "window.dimensions.columns=204",
                "-o", "window.dimensions.lines=52", "-e", "sh", "-c", script]
        env = {}
    return subprocess.Popen(argv, env={**os.environ, **env, **(extra or {})}, stdin=subprocess.DEVNULL,
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)


def stop(process):
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    process.wait()


def wait_file(process, path, timeout):
    deadline = time.monotonic() + timeout
    while not path.exists():
        if not alive(process):
            stop(process)
            raise SystemExit(f"target died while waiting for {path.name}")
        if time.monotonic() > deadline:
            stop(process)
            raise SystemExit(f"timeout waiting for {path.name}")
        time.sleep(0.01)


def fixtures():
    if not BIG.exists() or BIG.stat().st_size < 500 * 1024 * 1024:
        line = ("".join(chr(33 + (i * 7) % 94) for i in range(119)) + "\n").encode()
        with BIG.open("wb") as handle:
            for _ in range(500 * 1024 * 1024 // len(line) + 1):
                handle.write(line)
    rng = random.Random(0x5EED)
    with FIXTURE.open("w") as handle:
        for _ in range(10_100):
            used, parts = 0, []
            while used < 200:
                run = min(4 + rng.randrange(16), 200 - used)
                parts.append(f"\x1b[{rng.randrange(2)};{30 + rng.randrange(8)}m")
                parts.append("".join(chr(33 + rng.randrange(94)) for _ in range(run)))
                used += run
            handle.write("".join(parts) + "\x1b[0m\r\n")


def cold_start():
    results = {}
    commands = {
        "duskterm": f"exec {PROBE_BIN} -e sh -c \"printf '$ '; exec sleep 600\"",
        "alacritty": f"exec {ALACRITTY} --config-file {ALAC_CONFIG} -o font.size=12 -e {ROOT}/spikes/baseline/ready.sh",
    }
    for name, command in commands.items():
        out = SCRATCH / f"phase1-start-{name}.json"
        subprocess.run([str(XTASK), "bench", "--target", name, "--cmd", command, "--runs", str(RUNS), "--out", str(out)],
                       cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
        results[name] = json.loads(out.read_text())
        results[name].pop("command", None)
    return results


def idle_private(target):
    values = []
    for _ in range(RUNS):
        process = launch(target, "printf '$ '; exec sleep 600")
        time.sleep(2.5)
        if not alive(process):
            stop(process)
            raise SystemExit(f"{target} died while idle")
        values.append(private_mib(process.pid))
        stop(process)
    return summary(values)


def full_history(target):
    values = []
    for run in range(RUNS):
        done = SCRATCH / f"p1-hist-{target}-{run}"
        done.unlink(missing_ok=True)
        process = launch(target, f"sleep 1; cat '{FIXTURE}'; touch '{done}'; exec sleep 600")
        time.sleep(0.8)
        before = private_mib(process.pid)
        wait_file(process, done, 60)
        time.sleep(1.5)
        if not alive(process):
            stop(process)
            raise SystemExit(f"{target} died after history fill")
        values.append(private_mib(process.pid) - before)
        stop(process)
        done.unlink()
    return summary(values)


def idle_cpu(target):
    values = []
    for _ in range(RUNS):
        process = launch(target, "printf '$ '; exec sleep 600")
        time.sleep(2.5)
        first = Path(f"/proc/{process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        time.sleep(10)
        if not alive(process):
            stop(process)
            raise SystemExit(f"{target} died during idle CPU")
        last = Path(f"/proc/{process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        values.append((int(last[11]) + int(last[12]) - int(first[11]) - int(first[12])) / CLK / 10 * 100)
        stop(process)
    return summary(values)


def analyze(path):
    work, upper, frames = [], [], []
    for line in path.read_text().splitlines():
        event = json.loads(line)
        if event["event"] != "frame":
            continue
        if "work_ns" in event:
            work.append(event["work_ns"] / 1e6)
        if "upper_ns" in event:
            upper.append(event["upper_ns"] / 1e6)
        else:
            frames.append(event["t_ns"] / 1e6)
    return work, upper, frames


def latency():
    probe = SCRATCH / "p1-latency.jsonl"
    probe.unlink(missing_ok=True)
    process = launch("duskterm", "printf '$ '; exec cat", {"DT_PROBE_FILE": str(probe), "DT_PROBE_AUTO_INPUT": "200"})
    time.sleep(9)
    ok = alive(process)
    stop(process)
    if not ok:
        raise SystemExit("duskterm died during latency run")
    work, upper, _ = analyze(probe)
    probe.unlink()
    return {"app_work_lower_bound_ms": summary(work), "input_to_next_frame_upper_bound_ms": summary(upper)}


def throughput(target):
    seconds, gaps = [], []
    for run in range(RUNS):
        done = SCRATCH / f"p1-cat-{target}-{run}"
        probe = SCRATCH / f"p1-cat-{target}-{run}.jsonl"
        done.unlink(missing_ok=True)
        probe.unlink(missing_ok=True)
        extra = {"DT_PROBE_FILE": str(probe)} if target == "duskterm" else {}
        process = launch(target, f"sleep 1; cat '{BIG}'; touch '{done}'; exec sleep 600", extra)
        start = time.monotonic()
        wait_file(process, done, 180)
        seconds.append(time.monotonic() - start - 1)
        stop(process)
        if probe.exists():
            _, _, frames = analyze(probe)
            loaded = [f for f in frames if f >= 1000]
            gaps += [b - a for a, b in zip(loaded, loaded[1:])]
            probe.unlink()
        done.unlink()
    result = {"seconds": summary(seconds)}
    if gaps:
        result["frame_gap_ms"] = summary(gaps)
    return result


def headless():
    fixtures()
    result = {"environment": "headless mutter, 2560x1440 at 60 Hz, scale 1.0, Intel Arc iGPU", "targets": {}}
    for target in ("duskterm", "alacritty"):
        result["targets"][target] = {
            "idle_private_mib": idle_private(target),
            "full_history_extra_private_mib": full_history(target),
            "idle_cpu_percent": idle_cpu(target),
            "cat_500mb": throughput(target),
        }
    result["targets"]["duskterm"]["latency"] = latency()
    return result


def scale():
    values = {}
    for factor in ("1", "2"):
        samples = []
        for _ in range(RUNS):
            process = subprocess.Popen([str(PROBE_BIN), "-e", "sh", "-c", "printf '$ '; exec sleep 600"],
                                       env={**os.environ, "GPUI_X11_SCALE_FACTOR": factor}, stdin=subprocess.DEVNULL,
                                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
            time.sleep(2.5)
            if not alive(process):
                stop(process)
                raise SystemExit(f"duskterm died at scale {factor}")
            samples.append(private_mib(process.pid))
            stop(process)
        values[f"scale_{factor}.0_idle_private_mib"] = summary(samples)
    return {"evidence": "approximated", "environment": "Xvfb with lavapipe in an Arch container", **values}


if MODE == "desktop":
    (SCRATCH / "phase1-desktop.json").write_text(json.dumps(cold_start()))
elif MODE == "headless":
    (SCRATCH / "phase1-headless.json").write_text(json.dumps(headless()))
elif MODE == "scale":
    (SCRATCH / "phase1-scale.json").write_text(json.dumps(scale()))
elif MODE == "cat":
    part = SCRATCH / "phase1-headless.json"
    data = json.loads(part.read_text())
    for target in ("duskterm", "alacritty"):
        data["targets"][target]["cat_500mb"] = throughput(target)
    part.write_text(json.dumps(data))
elif MODE == "merge":
    merged = {"evidence": "measured unless labeled", "binary_bytes": RELEASE_BIN.stat().st_size,
              "cold_start_desktop": json.loads((SCRATCH / "phase1-desktop.json").read_text()),
              "runtime": json.loads((SCRATCH / "phase1-headless.json").read_text()),
              "scale": json.loads((SCRATCH / "phase1-scale.json").read_text())}
    (ROOT / "results/phase1-linux.json").write_text(json.dumps(merged, indent=2) + "\n")
