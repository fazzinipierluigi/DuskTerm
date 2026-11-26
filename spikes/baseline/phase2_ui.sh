#!/bin/bash
# Phase 2 UI flows driven with real X11 input. Needs the duskterm-smoke image and the probe binary.
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=/tmp/run
export DT_PROBE_WINDOW=900x600 DUSKTERM_CONFIG_DIR=/tmp/dt-config DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_DUMP=/tmp/dump.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR" /tmp/t; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1; echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/openbox.xml; openbox --config-file /tmp/openbox.xml >/dev/null 2>&1 & sleep 1
# A compositor and _GTK_FRAME_EXTENTS make GPUI draw its own chrome, as under GNOME.
xcompmgr >/dev/null 2>&1 & sleep 0.5
gcc -O1 -o /tmp/csd_hint /scripts/csd_hint.c -lX11 && /tmp/csd_hint >/dev/null
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.5; }
run() { xdotool type --delay 15 "$1"; xdotool key Return; sleep 0.4; }
shells() { pgrep -P "$APP" -c bash; }
# Window, Tabs location: Enter opens the dropdown, Down and Enter pick the next location.
# Window page: Down until the dump names the Tabs location row (Tabby's headings are skipped and
# rows such as Docking come before it); Return picks the next button.
row() { sed -n 's/^row=//p' /tmp/dump.txt 2>/dev/null; }
selected() { sed -n 's/^selected=//p' /tmp/dump.txt 2>/dev/null; }
# Each Down waits for the dump to show the new row, so a slow frame never lets keys pile up.
next_tabs_location() {
  rm -f /tmp/dump.txt
  for _ in 1 2 3 4 5 6 7 8 9 10; do xdotool key Tab; sleep 0.05; done
  for _ in $(seq 1 100); do [ "$(selected)" = Window ] && break; sleep 0.1; done
  for _ in $(seq 1 30); do
    local before; before=$(row)
    [ "$before" = 'Tabs location' ] && break
    xdotool key Down
    for _ in $(seq 1 100); do now=$(row); [ -n "$now" ] && [ "$now" != "$before" ] && break; sleep 0.05; done
  done
  key Return
}
threads() { ls "/proc/$APP/task" | wc -l; }

duskterm >/tmp/app.log 2>&1 &
APP=$!; window
check initial_shell "$(shells)" 1
BASE_THREADS=$(threads)
run 'tty > /tmp/t/first'

key ctrl+shift+t
check new_tab "$(shells)" 2
run 'tty > /tmp/t/second'
[ "$(cat /tmp/t/first)" != "$(cat /tmp/t/second)" ]; check tab_has_own_pty "$?" 0

key ctrl+shift+s
check split_right "$(shells)" 3
run 'tty > /tmp/t/third'
[ "$(cat /tmp/t/second)" != "$(cat /tmp/t/third)" ]; check split_has_own_pty "$?" 0

key ctrl+alt+Left
run 'tty > /tmp/t/left'
check focus_left "$(cat /tmp/t/left)" "$(cat /tmp/t/second)"

key ctrl+shift+d
check split_nested "$(shells)" 4
# A clean exit closes the pane by itself, as Tabby's "Auto" on session end.
run 'exit'; sleep 1
check close_nested_pane "$(shells)" 3
run 'tty > /tmp/t/after'
check focus_after_close "$(cat /tmp/t/after)" "$(cat /tmp/t/second)"
# The same for a whole tab: exit in a new tab's only pane closes the tab.
key ctrl+shift+t; sleep 0.5
check exit_tab_opened "$(shells)" 4
run 'exit'; sleep 1
check exit_closes_tab "$(shells)" 3

key alt+1
run 'tty > /tmp/t/back'
check switch_tab "$(cat /tmp/t/back)" "$(cat /tmp/t/first)"

key alt+2
key ctrl+shift+w
sleep 1
check close_tab_ends_shells "$(shells)" 1
check close_tab_releases_threads "$(threads)" "$BASE_THREADS"
run 'tty > /tmp/t/remaining'
check focus_after_tab_close "$(cat /tmp/t/remaining)" "$(cat /tmp/t/first)"

key ctrl+shift+z
# The closed tab held two panes.
check reopen_tab "$(shells)" 3
key ctrl+shift+w
sleep 0.5

key ctrl+shift+w
sleep 1
kill -0 "$APP" 2>/dev/null; check last_tab_closes_window "$?" 1
check close_logs_no_window_errors "$(grep -c 'window not found' /tmp/app.log)" 0
kill "$APP" 2>/dev/null
sleep 0.5

# --- palette and profile selector ---
duskterm >/tmp/app.log 2>&1 &
APP=$!; window
key ctrl+shift+p; xdotool type --delay 15 'split right'; sleep 0.3; key Return; sleep 0.5
check palette_runs_action "$(shells)" 2
key ctrl+shift+p; xdotool type --delay 15 'zzz'; sleep 0.2; key Escape
run 'tty > /tmp/t/palette'
[ -s /tmp/t/palette ]; check palette_escape_returns_focus "$?" 0
key ctrl+shift+e; xdotool type --delay 15 'bash'; sleep 0.3; key Return; sleep 0.5
check profile_selector_opens_tab "$(shells)" 3
key ctrl+shift+r; xdotool type --delay 15 'renamed'; sleep 0.2; key Return
check rename_tab "$(xdotool getwindowname "$W")" renamed
kill "$APP" 2>/dev/null
sleep 0.5

# --- settings and hot reload ---
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
duskterm >/tmp/app.log 2>&1 &
APP=$!; window
run 'stty size > /tmp/t/size1'
key ctrl+comma; next_tabs_location; key Escape
grep -q 'tabs_location = "bottom"' "$CONFIG"; check settings_saves "$?" 0
# A right click on the overlay must not move focus to the pane below.
key ctrl+comma; xdotool mousemove --window "$W" 450 300 click 3; sleep 0.3; next_tabs_location; key Escape
grep -q 'tabs_location = "left"' "$CONFIG"; check overlay_keeps_focus "$?" 0
printf 'version = 1\n[appearance]\ntabs_location = "top"\n[terminal]\nfont_size = 30.0\n' > "$CONFIG"; sleep 1
run 'stty size > /tmp/t/size2'
[ -s /tmp/t/size2 ] && [ "$(cat /tmp/t/size1)" != "$(cat /tmp/t/size2)" ]; check hot_reload "$?" 0
printf 'version = 1\n[terminal\nbroken' > "$CONFIG"; sleep 1
kill -0 "$APP" 2>/dev/null; check invalid_config_keeps_running "$?" 0
key ctrl+comma; next_tabs_location; key Escape
check invalid_config_not_overwritten "$(cat "$CONFIG")" "$(printf 'version = 1\n[terminal\nbroken')"
printf 'version = 1\n[terminal]\nfont_size = 14.0\n' > "$CONFIG"; sleep 1
run 'stty size > /tmp/t/size3'
check config_recovers "$(cat /tmp/t/size3)" "$(cat /tmp/t/size1)"
kill "$APP" 2>/dev/null
sleep 0.5

# --- session restore ---
SESSION=$DUSKTERM_CONFIG_DIR/session.toml
unset DUSKTERM_NO_SHELL_INTEGRATION
rm -f "$SESSION"; mkdir -p /tmp/t/dirA /tmp/t/dirB
duskterm >/tmp/app.log 2>&1 &
APP=$!; window; sleep 0.5
run 'cd /tmp/t/dirA'
key ctrl+shift+t; sleep 0.4
run 'cd /tmp/t/dirB'
key ctrl+shift+s; sleep 1.2
kill "$APP"; sleep 0.6
duskterm >/tmp/app.log 2>&1 &
APP=$!; window; sleep 0.8
check restore_panes "$(shells)" 3
run 'pwd > /tmp/t/restored_b'
check restore_cwd_active "$(cat /tmp/t/restored_b)" /tmp/t/dirB
key alt+1
run 'pwd > /tmp/t/restored_a'
check restore_cwd_other_tab "$(cat /tmp/t/restored_a)" /tmp/t/dirA
BEFORE_SECOND=$(cat "$SESSION")
duskterm >/tmp/app2.log 2>&1 &
APP2=$!; sleep 1.5
check second_instance_no_restore "$(pgrep -P "$APP2" -c bash)" 1
kill "$APP2"; sleep 0.8
check second_instance_keeps_session "$(cat "$SESSION")" "$BEFORE_SECOND"
kill "$APP"; sleep 0.6
BEFORE=$(cat "$SESSION")
duskterm -e sleep 30 >/tmp/app.log 2>&1 &
APP=$!; window; sleep 1
kill "$APP"; sleep 0.4
check command_mode_keeps_session "$(cat "$SESSION")" "$BEFORE"
echo 'tabs = [not valid' > "$SESSION"
duskterm >/tmp/app.log 2>&1 &
APP=$!; window; sleep 0.5
check corrupt_session_opens "$(shells)" 1
kill "$APP"; sleep 0.6
printf 'version = 1\nactive = 0\n[[tabs]]\nfocused = 0\n[tabs.layout]\nkind = "pane"\n[tabs.layout.pane]\ncwd = "/gone/dir"\n' > "$SESSION"
duskterm >/tmp/app.log 2>&1 &
APP=$!; window; sleep 0.5
check missing_cwd_opens "$(shells)" 1
run 'pwd > /tmp/t/gone'
[ -s /tmp/t/gone ]; check missing_cwd_shell_works "$?" 0
kill "$APP" 2>/dev/null
sleep 0.5

# --- window chrome (Tabby thin frame) ---
rm -f "$SESSION"; printf 'version = 1\n' > "$CONFIG"
geometry() { eval "$(xdotool getwindowgeometry --shell "$W")"; }
click_at() { xdotool mousemove "$1" "$2" click 1; sleep 0.6; }
state() { xprop -id "$W" _NET_WM_STATE; }
duskterm >/tmp/app.log 2>&1 &
APP=$!; window
# Leave room on screen for the move and resize flows.
xdotool windowsize "$W" 900 600; xdotool windowmove "$W" 50 50; sleep 0.6; geometry
check chrome_drawn_by_app "$(xprop -id "$W" _MOTIF_WM_HINTS | grep -c '0x2, 0x0, 0x0')" 1
# Window controls are flush in the right corner: the close button's hover color reaches the last
# pixel column and nothing but the controls lies right of x = width - 120 (3 buttons of 40 px).
px_at() { import -window root png:- | convert png:- -crop 1x1+$(($1))+$(($2)) txt:- | sed -n 's/.*(\([0-9]*\),\([0-9]*\),\([0-9]*\).*/\1,\2,\3/p' | head -1; }
xdotool mousemove $((X + 300)) $((Y + 300)); sleep 0.5
EDGE_IDLE=$(px_at $((X + WIDTH - 1)) $((Y + 19)))
xdotool mousemove $((X + WIDTH - 20)) $((Y + 19)); sleep 0.6
EDGE_HOVER=$(px_at $((X + WIDTH - 1)) $((Y + 19)))
[ -d /out ] && import -window root /out/controls.png
check close_hover_reaches_last_column "$([ -n "$EDGE_IDLE" ] && [ "$EDGE_IDLE" != "$EDGE_HOVER" ] && echo yes || echo "no:$EDGE_IDLE/$EDGE_HOVER")" yes
# No tab or gear pixel lies right of the controls: between the gear's right edge and the controls
# (x = width - 135 .. width - 121) every pixel is the empty bar color: that is the 15 px
# inset left of the controls, so the controls are flush and no tab pixel lies beyond them.
BAR=$(px_at $((X + WIDTH - 300)) $((Y + 19)))
GAP_OK=yes
for dx in 123 127 131 134; do [ "$(px_at $((X + WIDTH - dx)) $((Y + 19)))" = "$BAR" ] || GAP_OK="no:$dx"; done
check no_content_right_of_controls "$GAP_OK" yes
click_at $((X + 200 + 20)) $((Y + 19))
check plus_button_opens_tab "$(shells)" 2
click_at $((X + WIDTH - 150)) $((Y + 19))
check settings_opens_as_tab "$(xdotool getwindowname "$W")" Settings
click_at $((X + 100)) $((Y + 19))
[ "$(xdotool getwindowname "$W")" != Settings ]; check terminal_tab_hides_settings "$?" 0
# On the label of the third tab, clear of its close button; tabs narrow below 200 px when the bar is full.
click_at $((X + 430)) $((Y + 19))
check settings_tab_reselects "$(xdotool getwindowname "$W")" Settings
next_tabs_location; key Escape
grep -q 'tabs_location = "bottom"' "$CONFIG"; check settings_button_opens_settings "$?" 0
printf 'version = 1\n' > "$CONFIG"; sleep 1; geometry
click_at $((X + WIDTH - 60)) $((Y + 19))
state | grep -q MAXIMIZED_VERT; check maximize_button "$?" 0
geometry; click_at $((X + WIDTH - 60)) $((Y + 19))
state | grep -q MAXIMIZED_VERT; check restore_button "$?" 1
geometry; xdotool mousemove $((X + WIDTH - 250)) $((Y + 19)) click --repeat 2 --delay 80 1; sleep 0.8
state | grep -q MAXIMIZED_VERT; check double_click_maximizes "$?" 0
geometry; xdotool mousemove $((X + WIDTH - 250)) $((Y + 19)) click --repeat 2 --delay 80 1; sleep 0.8
geometry; BEFORE_X=$X
xdotool mousemove $((X + WIDTH - 250)) $((Y + 19)) mousedown 1; sleep 0.2
for _ in 1 2 3 4 5 6; do xdotool mousemove_relative --sync 10 8; sleep 0.05; done; xdotool mouseup 1; sleep 0.6
geometry; [ "$X" -gt "$BEFORE_X" ]; check drag_area_moves_window "$?" 0
BEFORE_WIDTH=$WIDTH
xdotool mousemove $((X + WIDTH - 2)) $((Y + HEIGHT / 2)) mousedown 1; sleep 0.2
xdotool mousemove_relative --sync -- -80 0; sleep 0.2; xdotool mouseup 1; sleep 0.6
geometry; [ "$WIDTH" -lt "$BEFORE_WIDTH" ]; check right_border_resizes "$?" 0
click_at $((X + WIDTH - 100)) $((Y + 19))
state | grep -q HIDDEN; check minimize_button "$?" 0
xdotool windowactivate "$W" 2>/dev/null; sleep 0.6; geometry
click_at $((X + WIDTH - 20)) $((Y + 19))
kill -0 "$APP" 2>/dev/null; check close_button_closes_window "$?" 1
kill "$APP" 2>/dev/null
sleep 0.5

# --- modules ---
export DUSKTERM_NO_SHELL_INTEGRATION=1
rm -f "$SESSION" /tmp/t/quick
printf 'version = 1\n[[module_settings.quick-cmds.commands]]\nname = "Write marker"\ntext = "touch /tmp/t/quick"\nrun = true\n' > "$CONFIG"
quick() { key ctrl+shift+p; xdotool type --delay 15 'quick'; sleep 0.3; key Return; xdotool type --delay 15 'marker'; sleep 0.3; key Return; sleep 0.4; }
modules_toggle() { key ctrl+comma; for _ in 1 2 3 4 5 6 7; do xdotool key Tab; sleep 0.05; done; key Return; key Escape; }
duskterm >/tmp/app.log 2>&1 &
APP=$!; window
quick
[ -e /tmp/t/quick ]; check module_command_runs "$?" 0
modules_toggle
grep -q 'quick-cmds = false' "$CONFIG"; check module_disable_saved "$?" 0
rm -f /tmp/t/quick; quick; key Escape; sleep 0.3
[ ! -e /tmp/t/quick ]; check disabled_module_hidden "$?" 0
modules_toggle
quick
[ -e /tmp/t/quick ]; check module_enabled_without_restart "$?" 0
kill "$APP" 2>/dev/null
[ "$FAILED" -ne 0 ] && tail -5 /tmp/app.log
exit "$FAILED"
