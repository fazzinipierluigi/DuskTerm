#!/bin/bash
# Background module with real X11 input: an image chosen in the settings shows behind the text.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-set DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_DUMP=$T/dump.txt DUSKTERM_TEST_TABS=$T/tabs.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
# The dump is rewritten on every change: retry a read that lands between truncate and write.
selected() { for _ in 1 2 3 4 5; do v=$(sed -n 's/^selected=//p' $T/dump.txt); [ -n "$v" ] && break; sleep 0.2; done; echo "$v"; }
duskterm >$T/app.log 2>&1 & APP=$!; window
magick -size 64x64 xc:'#ff0000' /tmp/bg.png
printf 'version = 1\n[modules]\nbackground = true\n[module_settings.background]\nopacity = 1.0\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!; window
pixel() { import -window root -crop 1x1+700+600 -depth 8 txt:- | grep -o '#[0-9A-F]\{6\}' | head -1; }
key ctrl+comma; sleep 0.3
for _ in $(seq 1 20); do [ "$(selected)" = Background ] && break; key Tab; done
check reached_background "$(selected)" "Background"
key Return; sleep 0.4; xdotool type --delay 20 '/tmp/bg.png'; sleep 0.4; key Return; sleep 0.5
grep -q 'image = "/tmp/bg.png"' "$CONFIG"; check image_saved "$?" 0
key Escape; sleep 1
[ -d /out ] && import -window root /out/background.png
check image_shows_behind_text "$(pixel)" "#FF0000"
kill "$APP" 2>/dev/null
exit "$FAILED"
