#!/bin/bash
# GUI regressions driven with real X11 input. Needs the duskterm-smoke image and the probe binary.
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root XDG_RUNTIME_DIR=/tmp/run DT_PROBE_WINDOW=600x400
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1000x800x24 >/dev/null 2>&1 & sleep 1; openbox >/dev/null 2>&1 & sleep 1
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | tail -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowmove --sync "$W" 40 40; xdotool windowactivate --sync "$W"; sleep 1; }
FAILED=0
cat > /tmp/m.py <<'P'
import os, sys, termios, tty
tty.setraw(0)
os.write(1, b"\x1b[?1002h\x1b[?1006hready")
with open("/tmp/mouse.bin", "ab", 0) as log:
    while True:
        log.write(os.read(0, 256))
P
duskterm -e python3 /tmp/m.py >/dev/null 2>&1 &
APP=$!; window
xdotool mousemove --window "$W" 100 100; sleep 0.2; xdotool mousedown 1; sleep 0.2; xdotool mousemove 980 780; sleep 0.3; xdotool mouseup 1; sleep 0.4
if grep -aqE '\[<0;[0-9]+;[0-9]+m' /tmp/mouse.bin; then echo "mouse_release_outside: ok"; else echo "mouse_release_outside: FAIL"; FAILED=1; fi
kill "$APP"; sleep 0.5
duskterm -e sh -c 'seq 1 200; exit 3' >/dev/null 2>&1 &
APP=$!; window; sleep 0.5
A=$(import -window "$W" png:- | md5sum); xdotool key shift+Prior; sleep 0.5; B=$(import -window "$W" png:- | md5sum)
if [ "$A" != "$B" ]; then echo "scroll_after_exit: ok"; else echo "scroll_after_exit: FAIL"; FAILED=1; fi
kill "$APP"
exit "$FAILED"
