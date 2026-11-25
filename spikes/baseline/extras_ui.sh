#!/bin/bash
# Search-web and save-output modules with real X11 input.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-extras DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_OPEN_URL=$T/opened.txt DUSKTERM_TEST_PICK=$T/pick
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR" $T/pick; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
printf 'version = 1\n' > $DUSKTERM_CONFIG_DIR/config.toml
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 1
xdotool type --delay 20 'clear; echo duskterm'; key Return; sleep 0.5
# Double click selects the word on the second line.
xdotool mousemove --window "$W" 30 50 click --repeat 2 --delay 80 1; sleep 0.5
key ctrl+shift+p; xdotool type --delay 20 'Search the selection'; sleep 0.3; key Return; sleep 0.8
check search_opens_browser "$(cat $T/opened.txt 2>/dev/null)" "https://www.google.com/search?q=duskterm"
key ctrl+shift+p; xdotool type --delay 20 'Save the output'; sleep 0.3; key Return; sleep 1
FILE=$(ls $T/pick/terminal-output-*.txt 2>/dev/null | head -1)
check output_saved "$(grep -c '^duskterm$' "$FILE" 2>/dev/null)" 1
[ "$FAILED" -ne 0 ] && tail -5 $T/app.log
kill $APP 2>/dev/null
exit $FAILED
