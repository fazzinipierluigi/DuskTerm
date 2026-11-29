# Optimization round, 2026-11-29 (channels and modules plan)

Release build (fat LTO) of `dc40c01` and its `bench-probe` twin, headless `mutter`,
`spikes/baseline/budgets.py` (`start 10`, `idle 5`), Intel Arc, 1-minute load under 1.6.

| Budget | Target | Result | Pass |
| --- | --- | --- | --- |
| Cold start (spawn to probe `ready`, 10 runs) | ≤ 150 ms | median 45.2 ms, p95 88.0 ms | yes |
| Idle anonymous memory | ≤ 35 MB | about 8.6 MiB (`Anonymous`), `Private_Clean` about 25 MiB | yes |
| Idle CPU (30 s) | ~0% | 0 ticks in every sample | yes |
| Binary | ≤ 60 MB | 50.8 MB | yes |

Threads at idle: 27, as in the last rounds.

What this plan added to the start path, and its cost:

- The updater is on by default: its daily check runs on the background executor after the first
  window; nothing waits for it.
- The Linux interface font: `gsettings` (or `kdeglobals`) is read on the background executor;
  the window paints with GPUI's default UI font until it answers, then repaints once.
- `Workspace::module_enabled` used to build a `Vec` of module states on every call; the per-frame
  quake check now uses `Registry::is_enabled`, which allocates nothing.
- Switchable modules off or on cost the same at idle (`modules-2026-11-29.md`).

No bottleneck with a large gain was found in what the plan touched.
