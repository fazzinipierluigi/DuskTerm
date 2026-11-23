#!/usr/bin/env python3
"""Compares raw and zstd embedded fonts. Usage: measure.py <output.json>. Run from spikes/font."""
import json, os, statistics, subprocess, sys

RUNS = 10


def build(feature, binary):
    target = f"target/{feature or 'none'}"
    args = ["cargo", "build", "--release", "--bin", binary, "--target-dir", target]
    if feature:
        args += ["--features", feature]
    subprocess.run(args, check=True, capture_output=True)
    return f"{target}/release/{binary}"


def summary(values):
    ordered = sorted(values)
    rank = max(1, (len(ordered) * 95 + 99) // 100)
    return {"n": len(ordered), "median": statistics.median(ordered), "p95": ordered[rank - 1], "max": ordered[-1]}


base = os.path.getsize(build(None, "baseline"))
result = {"evidence": "measured", "font": "JetBrainsMonoNerdFontMono v3.5.1, four styles",
          "baseline_binary_bytes": base, "strategies": {}}
for feature in ("raw", "compressed"):
    path = build(feature, "measure")
    entry = {"binary_bytes": os.path.getsize(path)}
    for styles in (1, 4):
        samples = [json.loads(subprocess.run([path, str(styles)], check=True, capture_output=True, text=True).stdout)
                   for _ in range(RUNS)]
        entry[f"styles_{styles}"] = {key: summary([s[key] for s in samples])
                                     for key in ("first_glyph_us", "all_glyphs_us", "rss_delta_kib", "anon_delta_kib")}
    result["strategies"][feature] = entry
shaping = build("raw", "shaping")
result["shaping"] = json.loads(subprocess.run([shaping], check=True, capture_output=True, text=True).stdout)
with open(sys.argv[1], "w") as handle:
    json.dump(result, handle, indent=2)
    handle.write("\n")
