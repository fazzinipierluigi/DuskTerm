# vttest results (Phase 1)

`vttest` 2.7 (20251205), 80×24, real key events, Xvfb with lavapipe. Driver: `spikes/baseline/vttest_run.sh`.
Screens were compared by eye against the text each test displays. Evidence: `measured`.

| Area | Result | Notes |
|---|---|---|
| Menu 1, cursor movement box at 80 columns | Pass | Border and inner frame are correct |
| Menu 1, autowrap with mixed control characters | Pass at 80 columns | |
| Menu 1, control characters inside ESC sequences | Pass | Four identical lines |
| Menu 1, leading zeros in ESC sequences | Pass | |
| Menu 2, wrap-around mode | Pass | |
| Menu 2, tab set and reset | Pass | |
| Menu 2, reverse video | Pass | |
| Menu 2, scroll regions, soft and jump | Pass | |
| 132-column mode (DECCOLM) | **Not supported** | The 132-column screens of menus 1 and 2 display wrongly. DuskTerm keeps the window size |
| Menus 3-12 | `unverified` | Character sets, double-size text, keyboard, reports, VT52, VT102, reset and xterm tests were not run |
| `esctest` | `unverified` | Not run |
