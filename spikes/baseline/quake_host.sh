#!/bin/bash
# Usage: dbus-run-session -- bash quake_host.sh <short scratch dir> <duskterm binary>
# (the Wayland socket path under the scratch dir must fit in 108 bytes).
# Host variant of quake_ui.sh for when the smoke container is unavailable: rootful Xwayland in
# headless mutter, with no window manager, so the flow focuses the window as one would.
S=$1; BIN=$2
export XDG_RUNTIME_DIR=$S/xdg; rm -rf $XDG_RUNTIME_DIR; mkdir -p $XDG_RUNTIME_DIR; chmod 700 $XDG_RUNTIME_DIR
SOCK=q$$
mutter --headless --wayland --no-x11 --virtual-monitor 1400x1000 --wayland-display $SOCK > $S/mutter.log 2>&1 &
M=$!
for _ in $(seq 1 100); do [ -S "$XDG_RUNTIME_DIR/$SOCK" ] && break; sleep 0.1; done
WAYLAND_DISPLAY=$SOCK Xwayland :47 -geometry 1200x900 -noreset -nolisten tcp > $S/xw.log 2>&1 &
X=$!
trap 'kill $APP $X $M 2>/dev/null' EXIT
sleep 2
export DISPLAY=:47; unset WAYLAND_DISPLAY XAUTHORITY; export XDG_SESSION_TYPE=x11
xdpyinfo 2>/dev/null | grep -E "dimensions|XTEST" | head
export DUSKTERM_CONFIG_DIR=$S/cfg DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_LOG=duskterm=debug; rm -rf $S/cfg; mkdir -p $S/cfg
printf 'version = 1\n[appearance]\ndock = "top"\ndock_fill = 0.5\ndock_space = 1.0\n[hotkeys]\n"toggle-window" = ["F12"]\n' > $S/cfg/config.toml
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
visible() { xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1; }
wait_visible() { for _ in $(seq 1 50); do [ -n "$(visible)" ] && return; sleep 0.1; done; }
wait_hidden() { for _ in $(seq 1 50); do [ -z "$(visible)" ] && return; sleep 0.1; done; }
f12() { xdotool key F12; sleep 0.3; }
geometry() { xdotool getwindowgeometry "$1" | sed -n 's/^ *Geometry: //p'; }
position() { xdotool getwindowgeometry "$1" | sed -n 's/^ *Position: \([0-9-]*,[0-9-]*\).*/\1/p'; }
$BIN > $S/app.log 2>&1 & APP=$!
wait_visible; W=$(visible); sleep 1.5
check window_appears "$([ -n "$W" ] && echo yes)" yes
check docked_size "$(geometry "$W")" "1200x450"
check docked_at_top "$(position "$W")" "0,0"
xdotool windowfocus --sync "$W"; sleep 0.3
f12; wait_hidden
check hotkey_hides "$(visible)" ""
f12; wait_visible
check hotkey_shows "$([ -n "$(visible)" ] && echo yes)" yes
check shown_docked_size "$(geometry "$(visible)")" "1200x450"
# No window manager here turns _NET_ACTIVE_WINDOW into focus: focus it as the WM would.
xdotool windowfocus --sync "$(visible)"; sleep 0.3
f12; wait_hidden
check hotkey_hides_again "$(visible)" ""
echo "--- app.log"; grep -i toggle $S/app.log
exit "$FAILED"
