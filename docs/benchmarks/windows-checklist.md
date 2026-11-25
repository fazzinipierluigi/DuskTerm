# DuskTerm Phase 0: Windows benchmark

> Phase 0 spike checklist, kept for history. The benchmark of the real app is the Windows kit
> in `bench/windows` (`cargo xtask win-kit`, guide in `bench/windows/README.md`).

Run this on the **personal Windows PC only**. Do not run it on the office PC.

## Requirements

- Rust 1.100 with the MSVC toolchain, and the Windows SDK (it provides `fxc.exe`).
- Optional: Alacritty and Tabby, for the comparison.

## Normal profile

```powershell
powershell -ExecutionPolicy Bypass -File .\run.ps1 -AlacrittyPath "C:\path\to\alacritty.exe"
```

## Office profile (approximation)

1. Install the optional Windows feature **Graphics Tools**, then open `dxcpl.exe`.
2. Add `spike-gpui.exe` under *Edit List* and select **Force WARP**.
3. Run the command below. The result is marked invalid if WARP was not really active.
4. Remove the app from the `dxcpl` list afterwards.

```powershell
powershell -ExecutionPolicy Bypass -File .\run.ps1 -Profile Office -SkipBuild -AlacrittyPath "C:\path\to\alacritty.exe"
```

## Manual checks

Open `spikes\gui-gpui\target\release\stage2.exe` and note pass, fail or not tested:

- [ ] Tabs, 2×2 panes, settings page and `Ctrl+Shift+P` palette work.
- [ ] Typing an accented character and using the emoji panel (`Win+.`) works. The prototype has no full IME support yet, so failure is expected and useful to record.
- [ ] Narrator reads the interface. GPUI has no accessibility layer, so failure is expected.
- [ ] Resizing the window stays smooth.

Send back `results-windows-normal.json`, `results-windows-office.json` and the notes.
