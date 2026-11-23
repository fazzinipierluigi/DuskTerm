# Result provenance

Early results do not embed their full environment. Treat this file as their provenance record.

- Machine: Linux reference PC, Arch, kernel 7.3.4, Intel Arc iGPU, GNOME Wayland, 2560×1440 at 59.95 Hz.
- Timing in `gpui-headless-linux.json`, `stage2-linux.json` and `gpui-lavapipe-linux.json`: headless `mutter` at 60 Hz.
- Scale: 1.0 only. **Scale 2.0 was not measured**, and it is required before budgets are signed off.
- Binaries came from the working tree just before the listed commit, so the commit is the closest record.
- `stage1.py` now keeps the harness environment for future runs.

| Result | Added in commit |
|---|---|
| `results/baseline-linux.json` | `4a74470` |
| `results/scrollback.json` | `0f91f8a` |
| `results/stage1-linux.json` | `fa9616b` |
| `results/gpui-headless-linux.json` | `0db8266` |
| `results/stage2-linux.json` | `346ab9c` |
| `results/font.json` | `41219af` |
| `results/wasm.json` | `feb9c70` |
| `results/gpui-lavapipe-linux.json` | commit that adds this file |
