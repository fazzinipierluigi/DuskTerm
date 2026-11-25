#!/bin/bash
# Highlight module with real X11 input: a rule paints "ERROR" with its own background.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-hl DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
red_pixels() { import -window root $T/shot.png; convert $T/shot.png -fill black +opaque '#550000' -fill white -opaque '#550000' -format '%[fx:int(mean*w*h)]' info:; }
cat > $DUSKTERM_CONFIG_DIR/config.toml <<'TOML'
version = 1
[modules]
highlight = true
[[module_settings.highlight.rules]]
text = "error"
color = "#ffffff"
background = "#550000"
TOML
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 1
BEFORE=$(red_pixels)
xdotool type --delay 20 'echo build ERROR found'; xdotool key Return; sleep 1
AFTER=$(red_pixels)
[ "$BEFORE" -lt 50 ] && [ "$AFTER" -gt 300 ]; check error_highlighted "$?" 0
[ -d /out ] && cp $T/shot.png /out/highlight.png
[ "$FAILED" -ne 0 ] && { echo "before=$BEFORE after=$AFTER"; tail -5 $T/app.log; }
kill $APP 2>/dev/null
exit $FAILED
