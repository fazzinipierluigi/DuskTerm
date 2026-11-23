#!/bin/bash
# Usage: dbus-run-session -- headless.sh <scratch> <command...>
# Runs a command inside an isolated headless compositor with a visible virtual monitor.
set -u
SCRATCH=$1; shift; SOCK=dt-bench-$$
mutter --headless --wayland --no-x11 --virtual-monitor "${HEADLESS_MONITOR:-1920x1080}" --wayland-display "$SOCK" >"$SCRATCH/mutter.log" 2>&1 &
M=$!
trap 'kill $M 2>/dev/null; wait $M 2>/dev/null' EXIT
for _ in $(seq 1 100); do [ -S "$XDG_RUNTIME_DIR/$SOCK" ] && break; sleep 0.1; done
[ -S "$XDG_RUNTIME_DIR/$SOCK" ] || { echo "compositor did not start"; exit 1; }
sleep 1
env -u DISPLAY WAYLAND_DISPLAY="$SOCK" XDG_SESSION_TYPE=wayland DT_DISPLAY_REFRESH_HZ=60 DT_DISPLAY_SCALE=1.0 "$@"
echo "command exit $?"
