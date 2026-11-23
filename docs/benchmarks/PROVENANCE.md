# Result provenance

Early results do not embed their full environment. Treat this file as their provenance record.

- Machine: Linux reference PC, Arch, kernel 7.3.4, Intel Arc iGPU, GNOME Wayland, 2560×1440 at 59.95 Hz.
- Timing in `gpui-headless-linux.json`, `stage2-linux.json` and `gpui-lavapipe-linux.json`: headless `mutter` at 60 Hz.
- Scale: 1.0 only. **Scale 2.0 was not measured**, and it is required before budgets are signed off.
- Binaries came from the working tree just before the listed commit, so the commit is the closest record.
- `stage1.py` now keeps the harness environment for future runs.

| Result | Added in commit (after the history rewrite) |
|---|---|
| `results/baseline-linux.json` | `0ad0e52` |
| `results/scrollback.json` | `4a03fa7` |
| `results/stage1-linux.json` | `2b59186` |
| `results/gpui-headless-linux.json` | `ffd2fef` |
| `results/stage2-linux.json` | `aba0b61` |
| `results/font.json` | `6861d6f` |
| `results/wasm.json` | `fc14c5a` |
| `results/gpui-lavapipe-linux.json` | `e8ebc5e` |
