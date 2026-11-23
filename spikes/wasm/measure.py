#!/usr/bin/env python3
"""Compares wasmtime and wasmi. Usage: measure.py <output.json>. Run from spikes/wasm."""
import json, os, statistics, subprocess, sys

RUNS = 10
NUMERIC = ("runtime_rss_kib", "module_rss_kib", "instance_rss_kib", "compile_us", "instantiate_us", "call_ns", "work_ms")


def build(feature):
    target = f"target/{feature or 'none'}"
    args = ["cargo", "build", "--release", "--target-dir", target]
    if feature:
        args += ["--features", feature]
    subprocess.run(args, check=True, capture_output=True)
    return f"{target}/release/spike-wasm"


base = os.path.getsize(build(None))
result = {"evidence": "measured", "baseline_binary_bytes": base, "runtimes": {}}
for feature in ("wasmtime-host", "wasmi-host"):
    path = build(feature)
    samples = [json.loads(subprocess.run([path], check=True, capture_output=True, text=True).stdout) for _ in range(RUNS)]
    entry = {"binary_delta_bytes": os.path.getsize(path) - base, "runs": RUNS}
    for key in NUMERIC:
        entry[key] = statistics.median(s[key] for s in samples)
    for key in ("memory_limit_enforced", "trap_isolated", "runaway_stopped", "component_model"):
        entry[key] = all(s[key] for s in samples)
    entry["runaway_stop_ms"] = statistics.median(s["runaway_stop_ms"] for s in samples)
    if samples[0]["component_call_ns"] is not None:
        entry["component_call_ns"] = statistics.median(s["component_call_ns"] for s in samples)
    entry["checksums_match"] = len({s["checksum"] for s in samples}) == 1
    result["runtimes"][feature.removesuffix("-host")] = entry
with open(sys.argv[1], "w") as handle:
    json.dump(result, handle, indent=2)
    handle.write("\n")
