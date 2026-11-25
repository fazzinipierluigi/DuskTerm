#!/bin/bash
# Quake docking with real X11 input: the window docks to the top edge and the global
# toggle-window hotkey (F12 here) hides and shows it.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DUSKTERM_CONFIG_DIR=$T/dt-quake DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
printf 'version = 1\n[appearance]\ndock = "top"\ndock_fill = 0.5\ndock_space = 1.0\n[hotkeys]\n"toggle-window" = ["F12"]\n' \
  > "$DUSKTERM_CONFIG_DIR/config.toml"
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
visible() { xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1; }
wait_visible() { for _ in $(seq 1 50); do [ -n "$(visible)" ] && return; sleep 0.1; done; }
wait_hidden() { for _ in $(seq 1 50); do [ -z "$(visible)" ] && return; sleep 0.1; done; }
# F12 is grabbed on the root window, so the key goes to the app wherever focus is.
f12() { xdotool key F12; sleep 0.3; }
geometry() { xdotool getwindowgeometry "$1" | sed -n 's/^ *Geometry: //p'; }
# openbox decorates the window: its frame, not the client, sits on the screen's top edge.
frame_position() {
  local pos ext; pos=$(xdotool getwindowgeometry "$1" | sed -n 's/^ *Position: \([0-9-]*\),\([0-9-]*\).*/\1 \2/p')
  ext=$(xprop -id "$1" _NET_FRAME_EXTENTS | sed -n 's/.*= \([0-9]*\), \([0-9]*\), \([0-9]*\), .*/\1 \3/p')
  set -- $pos $ext; echo "$(( $1 - ${3:-0} )),$(( $2 - ${4:-0} ))"; }
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 150); do [ -n "$(visible)" ] && break; sleep 0.1; done
wait_visible; W=$(visible); sleep 1
check window_appears "$([ -n "$W" ] && echo yes)" yes
check docked_size "$(geometry "$W")" "1200x450"
check docked_at_top "$(frame_position "$W")" "0,0"
[ -d /out ] && import -window root /out/docked.png
xdotool windowactivate --sync "$W" 2>/dev/null; sleep 0.3
f12; wait_hidden
check hotkey_hides "$(visible)" ""
f12; wait_visible
check hotkey_shows "$([ -n "$(visible)" ] && echo yes)" yes
check shown_docked_size "$(geometry "$(visible)")" "1200x450"
check shown_focused "$(xdotool getactivewindow 2>/dev/null)" "$(visible)"
f12; wait_hidden
check hotkey_hides_again "$(visible)" ""
hotkey_thread() { grep -lx quake-hotkey /proc/"$1"/task/*/comm 2>/dev/null | wc -l; }
check grab_thread_while_docked "$(hotkey_thread "$APP")" 1
kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null
# Undocked with Tabby's default chord: no grab thread, and Ctrl-Space reaches the shell as NUL.
printf 'version = 1\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
duskterm >$T/app2.log 2>&1 & APP=$!
for _ in $(seq 1 150); do [ -n "$(visible)" ] && break; sleep 0.1; done
wait_visible; W=$(visible); sleep 1
xdotool windowactivate --sync "$W" 2>/dev/null; sleep 0.5
check no_grab_thread_undocked "$(hotkey_thread "$APP")" 0
xdotool type --delay 20 'head -c1 | od -An -c > /tmp/nul.txt'; xdotool key Return; sleep 0.5
xdotool key ctrl+space; sleep 0.2; xdotool key Return; sleep 1
check ctrl_space_reaches_shell "$(tr -d ' ' < /tmp/nul.txt 2>/dev/null)" '\0'
check ctrl_space_keeps_window "$([ -n "$(visible)" ] && echo yes)" yes
kill "$APP" 2>/dev/null
[ "$FAILED" = 0 ] || { echo "--- app.log"; tail -20 $T/app.log; }
exit "$FAILED"
