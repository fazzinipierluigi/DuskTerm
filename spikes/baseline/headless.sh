#!/bin/bash
# Usage: headless.sh <repo> <scratch>. Runs the GPUI recheck inside an isolated headless compositor.
set -u
REPO=$1; SCRATCH=$2; SOCK=dt-bench-$$
mutter --headless --wayland --no-x11 --virtual-monitor 1920x1080 --wayland-display "$SOCK" >"$SCRATCH/mutter.log" 2>&1 &
M=$!
trap 'kill $M 2>/dev/null; wait $M 2>/dev/null' EXIT
for _ in $(seq 1 100); do [ -S "$XDG_RUNTIME_DIR/$SOCK" ] && break; sleep 0.1; done
[ -S "$XDG_RUNTIME_DIR/$SOCK" ] || { echo "compositor did not start"; tail -5 "$SCRATCH/mutter.log"; exit 1; }
sleep 1
env -u DISPLAY WAYLAND_DISPLAY="$SOCK" XDG_SESSION_TYPE=wayland DT_DISPLAY_REFRESH_HZ=60 DT_DISPLAY_SCALE=1.0 \
  python3 "$REPO/spikes/baseline/gpui_recheck.py" "$REPO" "$SCRATCH" "$REPO/results/gpui-headless-linux.json"
echo "recheck exit $?"
