# Pane header bar (owner, 2026-11-27)

The owner, watching the first benchmark on the personal laptop: resizing splits is ergonomic, but each
pane needs a mini bar on top to move it, rearrange the layout and close it.

Owner choices (2026-11-27):
- Visible only when the tab has 2+ panes; a setting offers Only when split (default) / Always / Never.
- Bar content: pane title, drag handle (the bar itself), split right, split down, maximize/restore, close.
- Drag by the bar: drop on the left/right/top/bottom edge of another pane docks it there (layout rebuilt);
  drop on the center swaps the two; drop on the tab bar makes it its own tab, drop on another tab moves it
  into that tab; drop outside the window opens it in a new window.

Rules: CLAUDE.md applies (English code/commits, clippy::pedantic, no unwrap/expect outside tests, no push, no
`git stash`, GUI flows only in the Xvfb container, never on the owner's desktop). Verify:
`.superpowers/sdd/2026-11-26-pre-benchmark-realism/verify.sh`, commit only after `verify: ok`. Record the
owner decisions in `docs/AUTONOMOUS-DECISIONS.md`. Budgets: no idle cost (no timers, no extra allocations
while not dragging), latency and 500 MB `cat` unchanged. tmux control panes map every move to tmux commands
(`swap-pane`, `move-pane`/`join-pane`, `break-pane`), never to local-only changes.

### Task 1: Header bar and buttons

- [x] Step 1: Failing tests: bar shown only with 2+ panes under the default setting (Always/Never respected); split right/down create the pane next to this one; maximize shows only this pane and restore brings back the exact layout and sizes; close closes only this pane (same confirmation as closing a busy pane); title follows the pane's title.
- [x] Step 2: Run the tests. Expected: FAIL.
- [x] Step 3: Implement (theme tokens: surface bar, text title, muted icons, primary for the focused pane; height fits the 400×300 minimum; labels truncate with an ellipsis; Italian strings).
- [x] Step 4: Run the tests and a flow (split, maximize, restore, close from the bar; screenshots).
- [x] Step 5: Commit `feat(panes): header bar with split, maximize and close`.

### Task 2: Drag to rearrange inside a tab

- [x] Step 1: Failing tests on the split tree: dock on each of the 4 sides of another pane, swap at center, dropping on itself does nothing, sizes stay sensible (the moved pane takes half of its target), the tree stays normalized (no single-child splits), tmux control panes emit the matching tmux commands.
- [x] Step 2: Run the tests. Expected: FAIL.
- [x] Step 3: Implement the drag: drop-zone highlight over the target pane while dragging, Escape cancels, PTYs and scrollback move untouched.
- [x] Step 4: Run the tests and a flow with real mouse drags (each zone, swap, cancel).
- [x] Step 5: Commit `feat(panes): drag a pane to dock or swap it`.

### Task 3: Drag to the tab bar and out of the window

- [x] Step 1: Failing tests: drop on the empty tab bar makes the pane its own tab; drop on another tab moves it into that tab (docked on the right of its focused pane); the last pane of a tab moved away closes that tab (last-tab rule kept); drop outside the window opens a new window with that pane (check first whether the app supports several windows in one process; if not, add it for this case and say so).
- [x] Step 2: Run the tests. Expected: FAIL.
- [x] Step 3: Implement (tmux: `break-pane` for a new tab, `join-pane` into another tab of the same session; a pane cannot move between different tmux sessions or into a local tab, refuse with a notice).
- [x] Step 4: Run the tests and a flow (tab bar, other tab, outside the window); session.toml restores the new layout.
- [x] Step 5: Commit `feat(panes): drag a pane into another tab or a new window`.

### Task 4: Close

- [ ] Step 1: Optimization check: idle memory/CPU with the bar shown, latency and 500 MB `cat` unchanged.
- [ ] Step 2: Report to the owner in Italian.
- [x] Fix before measuring: tmux control panes sized under the bar (refresh-client and per-pane mapping), flow check of pane_height
- [x] Fix before measuring: one cursor blink per window (only the focused pane blinks), idle CPU and repaints/s before and after
