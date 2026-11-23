#!/usr/bin/env python3
"""Stage 1 measurements. Usage: stage1.py <repo> <scratch-dir> <output.json>."""
import json, os, signal, statistics, subprocess, sys, tempfile, time
from pathlib import Path

ROOT, SCRATCH, OUT = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
RUNS = 10
ICED = ROOT / "spikes/gui-iced/target/release/spike-iced"
GPUI = ROOT / "spikes/gui-gpui/target/release/spike-gpui"
ALAC = ROOT / ".tools/bin/alacritty"
XTASK = ROOT / "target/debug/xtask"
BIG = SCRATCH / "cat-500m.txt"
CLK = os.sysconf("SC_CLK_TCK")


def alac_argv(script):
    return [str(ALAC), "--config-file", str(ROOT / "spikes/baseline/alacritty.toml"), "-o", "font.size=12",
            "-o", "window.dimensions.columns=133", "-o", "window.dimensions.lines=42", "-e", "sh", "-c", script]


TARGETS = {
    "iced": lambda script: ([str(ICED)], {"DT_SPIKE_CMD": script}),
    "gpui": lambda script: ([str(GPUI)], {"DT_SPIKE_CMD": script}),
    "alacritty": lambda script: (alac_argv(script), {}),
}


def summary(values):
    ordered = sorted(values)
    if not ordered:
        return None
    rank = max(1, (len(ordered) * 95 + 99) // 100)
    return {"n": len(ordered), "median": statistics.median(ordered), "p95": ordered[rank - 1],
            "min": ordered[0], "max": ordered[-1]}


def launch(name, script, extra=None):
    argv, env = TARGETS[name](script)
    full = {**os.environ, **env, **(extra or {})}
    return subprocess.Popen(argv, env=full, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, start_new_session=True)


def stop(process):
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    process.wait()


def latencies(path):
    pending, values = [], []
    for line in Path(path).read_text().splitlines():
        event = json.loads(line)
        if event["event"] == "input":
            pending.append(event["t_ns"])
        elif event["event"] == "frame":
            values += [(event["t_ns"] - t) / 1e6 for t in pending]
            pending = []
    return values


def cpu_ticks(pid):
    stat = Path(f"/proc/{pid}/stat").read_text()
    fields = stat[stat.rfind(")") + 2:].split()
    return int(fields[11]) + int(fields[12])


def startup_memory(name):
    if name == "alacritty":
        command = "exec " + " ".join([str(ALAC), "--config-file", str(ROOT / "spikes/baseline/alacritty.toml"),
                                      "-o font.size=12 -o window.dimensions.columns=133 -o window.dimensions.lines=42",
                                      "-e", str(ROOT / "spikes/baseline/ready.sh")])
    else:
        binary = ICED if name == "iced" else GPUI
        command = f"DT_SPIKE_CMD=\"printf '$ '; exec sleep 600\" exec {binary}"
    out = SCRATCH / f"stage1-{name}.json"
    subprocess.run([str(XTASK), "bench", "--target", name, "--cmd", command, "--runs", str(RUNS), "--out", str(out)],
                   cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
    report = json.loads(out.read_text())
    keys = ("startup_ms", "rss_kib", "rss_anon_kib", "rss_file_kib", "pss_kib", "gpu_kib", "environment")
    return {key: report[key] for key in keys}


def input_latency(name):
    with tempfile.NamedTemporaryFile(dir=SCRATCH, suffix=".jsonl", delete=False) as handle:
        probe = handle.name
    process = launch(name, "printf '$ '; exec cat", {"DT_PROBE_FILE": probe, "DT_SPIKE_AUTO_INPUT": "200"})
    time.sleep(9)
    alive = process.poll() is None
    stop(process)
    if not alive:
        raise SystemExit(f"{name} crashed during the latency run")
    values = latencies(probe)
    os.unlink(probe)
    return {"alive": alive, "ms": summary(values)}


def idle_cpu(name):
    process = launch(name, "printf '$ '; exec sleep 600")
    time.sleep(3)
    if process.poll() is not None:
        raise SystemExit(f"{name} exited before the idle CPU run")
    before = cpu_ticks(process.pid)
    time.sleep(30)
    if process.poll() is not None:
        raise SystemExit(f"{name} crashed during the idle CPU run")
    after = cpu_ticks(process.pid)
    stop(process)
    return (after - before) / CLK / 30 * 100


def throughput(name):
    seconds, during = [], []
    for run in range(RUNS):
        done = SCRATCH / f"done-{name}-{run}"
        done.unlink(missing_ok=True)
        probe = SCRATCH / f"cat-{name}-{run}.jsonl"
        probe.unlink(missing_ok=True)
        extra = {"DT_PROBE_FILE": str(probe), "DT_SPIKE_AUTO_INPUT": "60"} if name != "alacritty" else {}
        start = time.monotonic()
        process = launch(name, f"sleep 1; cat '{BIG}'; touch '{done}'; exec sleep 600", extra)
        while not done.exists():
            if process.poll() is not None or time.monotonic() - start > 180:
                stop(process)
                raise SystemExit(f"{name} run {run} did not finish")
            time.sleep(0.01)
        seconds.append(time.monotonic() - start - 1)
        stop(process)
        if probe.exists():
            during += latencies(probe)
            probe.unlink()
        done.unlink(missing_ok=True)
    return {"seconds": summary(seconds), "input_latency_during_cat_ms": summary(during)}


def software_start(name, env):
    with tempfile.NamedTemporaryFile(dir=SCRATCH, suffix=".jsonl", delete=False) as handle:
        probe = handle.name
    process = launch(name, "printf '$ '; exec sleep 600", {"DT_PROBE_FILE": probe, **env})
    deadline = time.monotonic() + 15
    ready = False
    while time.monotonic() < deadline and process.poll() is None:
        if '"ready"' in Path(probe).read_text():
            ready = True
            break
        time.sleep(0.05)
    code = process.poll()
    stop(process)
    os.unlink(probe)
    return {"ready": ready, "exit_code": code}


def main():
    if not BIG.exists() or BIG.stat().st_size < 500 * 1024 * 1024:
        line = (("".join(chr(33 + (i * 7) % 94) for i in range(119))) + "\n").encode()
        with BIG.open("wb") as handle:
            for _ in range(500 * 1024 * 1024 // len(line) + 1):
                handle.write(line)
    results = {"evidence": "measured", "machine": "linux reference", "notes": [
        "Latency is input message to built frame, through PTY echo, excluding OS delivery and vsync wait.",
        "Alacritty cold start means shell started. Spike cold start means first frame with PTY output.",
        "Spikes have no blinking cursor, so idle CPU covers the event loop only."], "targets": {}}
    for name in TARGETS:
        entry = {}
        if name != "alacritty":
            entry["input_latency"] = input_latency(name)
            time.sleep(3)
        entry["memory_startup"] = startup_memory(name)
        entry["idle_cpu_percent"] = idle_cpu(name)
        entry["cat_500mb"] = throughput(name)
        time.sleep(5)
        results["targets"][name] = entry
        OUT.write_text(json.dumps(results, indent=2) + "\n")
    no_vulkan = {"VK_ICD_FILENAMES": "/nonexistent.json", "VK_DRIVER_FILES": "/nonexistent.json",
                 "WGPU_BACKEND": "vulkan"}
    results["software_rendering"] = {
        "iced_tiny_skia": software_start("iced", {"ICED_BACKEND": "tiny-skia"}),
        "iced_no_vulkan_auto_fallback": software_start("iced", no_vulkan),
        "gpui_no_vulkan": software_start("gpui", no_vulkan),
    }
    lvp = list(Path("/usr/share/vulkan/icd.d").glob("lvp_icd*.json"))
    results["software_rendering"]["gpui_lavapipe"] = (
        software_start("gpui", {"VK_ICD_FILENAMES": str(lvp[0]), "VK_DRIVER_FILES": str(lvp[0])})
        if lvp else {"ready": None, "note": "lavapipe not installed"})
    OUT.write_text(json.dumps(results, indent=2) + "\n")


main()
