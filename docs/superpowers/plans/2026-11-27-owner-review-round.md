# Owner review round (2026-11-27)

Owner decisions of 2026-11-27, answered on the open list:

1. Dusk Term stays exactly as given (contrast below threshold accepted).
2. Resize: no reflow while dragging; reflow (and the PTY size) on release.
3. All theme corrections proposed by the controller.
4. Stats bar CPU under software rendering: leave as is (users who want performance turn it off).
5. Settings sidebar at narrow widths: check what Tabby does and match it.
6. v1 configs migrate to Dusk Term.
7. Keep the theme dump tool; add in-app theme customization (custom colors can't be chosen today).
8. Fix the known issues.

Rules for every task: CLAUDE.md applies (English code/commits, clippy::pedantic, no unwrap/expect outside
tests, no push, no `git stash`, GUI flows only in the Xvfb container / headless mutter, never on the
owner's visible desktop). Verify script: `.superpowers/sdd/2026-11-26-pre-benchmark-realism/verify.sh`;
commit only after `verify: ok`. Each task records its owner decision row in
`docs/AUTONOMOUS-DECISIONS.md` under "Owner decisions (2026-11-27)".

### Task 1: Resize reflows on release, not while dragging

- [x] Step 1: Investigate why `spikes/baseline/resize_ui.sh` now reports 3 FAILs (`maximize_fills_from_scrollback`, `shrink_grow_same_screen`, `scrolled_view_follows_content`) when it passed 28/28 at `cc83d2d`; fix the cause (flow environment or regression).
- [x] Step 2: Write failing tests: during a drag (size changes closer than the settle delay) the grid is not reflowed and the PTY is not resized; after the size has been stable for the settle delay one reflow runs and the PTY gets the final size; a single maximize/restore still reflows at once.
- [x] Step 3: Implement (rows only cut/padded in view while dragging; one reflow + one SIGWINCH on release; settle delay ≤ 120 ms or the platform's resize-end event where GPUI exposes it).
- [x] Step 4: Run tests and `resize_ui.sh` (all ok); measure a drag with 100 000 lines of scrollback (frame times before/after).
- [x] Step 5: Commit `fix(term): reflow once when a resize settles`.

### Task 2: Theme corrections

- [x] Step 1: Write failing tests: "Follow the system theme" picks a dark UI theme and a light UI theme from the system preference (defaults Dusk Term / Light Raccoon, both selectable); Tabby's "Follow the color scheme" stays, with the correct Italian label; every built-in theme has a coordinated terminal scheme and a new "Follow the UI theme" scheme choice (default for new configs, explicit choices kept); muted, warning and success reach ≥ 4.5:1 on background and surface in the eight Raccoon/Charcoal/Paper/Focus themes by lightness only (Dusk Term unchanged, decision 1); the light-slot accent under "Follow the color scheme" is Light Raccoon's accent; violet differs per theme; v1 configs migrate to Dusk Term.
- [x] Step 2: Run the tests. Expected: FAIL.
- [x] Step 3: Implement, update `docs/ui-themes.md`, the Italian catalog and the theme explorer dump.
- [x] Step 4: Run the tests and `settings_ui.sh`; screenshots of every theme light and dark through the fake portal.
- [x] Step 5: Commit `feat(appearance): follow the system theme, coordinated schemes, readable status colors`.

### Task 3: In-app theme customization

- [x] Step 1: Check what Tabby's settings sidebar does at narrow window widths and match it (replace the icon-only rail under 720 px if Tabby differs).
- [x] Step 2: Write failing tests: create a custom theme from any theme, edit each of the ten colors (color picker and hex field, reusing the tab color picker), live preview, save writes a valid `themes/<name>.toml`, rename, delete, invalid hex refused.
- [x] Step 3: Implement the editor in Settings (Window > Theme: "Customize…").
- [x] Step 4: Run the tests and a flow: create, edit, save, reload, delete.
- [x] Step 5: Commit `feat(appearance): edit custom UI themes in settings`.

### Task 4: Known issues: tmux

- [x] Step 1: Write failing tests: control-mode tabs are restored after a restart (re-attach to the same session, local and over SSH); pause-after flow control keeps up with a 500 MB `cat` inside a control pane without stalls or lost output.
- [x] Step 2: Run the tests. Expected: FAIL.
- [x] Step 3: Implement.
- [x] Step 4: Run the tests and `tmux_ui.sh`; measure the 500 MB `cat` in a control pane against a plain pane.
- [x] Step 5: Commit `fix(tmux): restore control tabs and keep up under heavy output`.

### Task 5: Known issues: window and Windows

- [x] Step 1: Write failing tests: the restored window fits the monitor work area (panels and docks excluded: X11 `_NET_WORKAREA`, Windows `SPI_GETWORKAREA`, macOS `visibleFrame`); a second instance opens offset from the first instead of on top of it; the Windows Job Object applies before the child runs (suspended spawn, assign, resume); harness hook events work on Windows (named pipe for the mcp-server socket); `PATHEXT` handling.
- [x] Step 2: Run the tests. Expected: FAIL.
- [x] Step 3: Implement.
- [x] Step 4: Run the tests, the window flows and the Windows check; run the Windows paths under Wine where possible and say which were not run.
- [x] Step 5: Commit `fix(window): work area, second instance, Windows job and hook events`.

### Task 6: Close the round

- [x] Step 1: Merge every task branch into `develop`; `verify: ok` on the merge.
- [x] Bug last tab: failing test for the window closing while Settings is open
- [x] Bug last tab: fix, the window closes only with its last tab of any kind
- [x] Bug last tab: Xvfb flow check (Settings stays, closing it exits) and verify: ok
- [x] Bug last tab: commit fix(tabs): close the window only with its last tab of any kind
- [x] Step 2: Optimization round (idle memory, cold start, latency, 500 MB `cat`, binary size) against the budgets.
- [ ] Step 3: Rebuild both Windows kits (gnu and msvc-xwin) from the final commit, each with its own zip name.
- [ ] Step 4: Report to the owner in Italian.
