# GPUI Stage 2 results and capability matrix

Prototype: tab bar, nested 2×2 split with four live PTY panes, settings page with forms and
lists, command palette (`spikes/gui-gpui/src/bin/stage2.rs`). Raw data: `results/stage2-linux.json`.

## Load test

500 MB `cat` in pane 0 while pane 1 echoes input, 10 runs, headless `mutter`, 1280×800. `measured`.

| Metric | Median | p95 | Max |
|---|---:|---:|---:|
| Pane 1 app work per input (lower bound, excludes GPU submission) | 1.39 ms | 3.38 ms | 7.84 ms |
| Frame gap | 16.65 ms | 18.44 ms | 23.71 ms |
| `cat` time | 7.51 s | 7.84 s | |
| Anonymous RSS, four idle panes | 9.39 MiB | 9.46 MiB | |
| Anonymous RSS after `cat` | 10.64 MiB | 10.86 MiB | |
| `VmRSS`, four idle panes | 122.99 MiB | 123.30 MiB | |

The `cat` fixture is highly repetitive, so the post-`cat` memory is a best case for scrollback.

## Capabilities

| Capability | Status | Evidence | Label |
|---|---|---|---|
| Wayland | Works | Prototype run | `measured` |
| X11 through XWayland | Starts, renders and echoes input | Prototype run | `measured` |
| Native X11 session | Not run | | `unverified` |
| Software Vulkan (lavapipe) | Works | Stage 1 spike run | `measured` |
| No Vulkan driver on Linux | **Panics at startup** | Stage 1 spike run | `measured` |
| Windows WARP | Should work through adapter enumeration | GPUI source only | `unverified` |
| IME | Framework support on Wayland, X11 and Windows. Prototype does not implement `InputHandler` | GPUI source only | `unverified` |
| Accessibility | **No AccessKit, UI Automation or AT-SPI code in GPUI 0.2.2** | GPUI source search | `measured` |
| Frameless window | Options exist (`titlebar`, `window_decorations`) | GPUI source only | `unverified` |
| Quake dropdown | **No layer-shell or global hotkey support in GPUI.** Needs our own platform code | GPUI source search | `measured` |
| Windows and macOS prototype | Not run | | `unverified` |
| Visual review of the prototype | Not done by a person | | `unverified` |
