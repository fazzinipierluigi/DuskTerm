#!/bin/bash
# Tabby's tab colors with real X11 input: the tab menu's Color, then Blue.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-color DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
blue_pixels() { import -window root $T/shot.png; convert $T/shot.png -fill black +opaque '#0275d8' -fill white -opaque '#0275d8' -format '%[fx:int(mean*w*h)]' info: 2>/dev/null; }
printf 'version = 1\n' > $DUSKTERM_CONFIG_DIR/config.toml
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 1
BEFORE=$(blue_pixels)
xdotool mousemove --window "$W" 120 19 click 3; sleep 0.5
for _ in 1 2 3 4 5 6; do key Down; done; key Return; sleep 0.5
key Down; key Return; sleep 0.8
AFTER=$(blue_pixels)
[ "$BEFORE" -lt 10 ] && [ "$AFTER" -gt 10 ]; check tab_colored_blue "$?" 0
[ -d /out ] && cp $T/shot.png /out/tab-color.png
[ "$FAILED" -ne 0 ] && echo "before=$BEFORE after=$AFTER"
kill $APP 2>/dev/null
exit $FAILED
