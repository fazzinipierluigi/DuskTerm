#!/bin/bash
# Start page: with no tab open, Dusk and Tabby's start commands; New terminal opens a shell.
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
printf 'version = 1\n[terminal]\nauto_open = false\n[general]\nrecover_tabs = false\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!; window; sleep 1.5
check starts_without_a_shell "$(pgrep -P "$APP" -c bash)" 0
[ -d /out ] && import -window root /out/start-page.png
# The first command, under the mascot and the name, in the 1100x750 window at the screen's top left.
xdotool mousemove 600 515 click 1; sleep 1.5
check new_terminal_opens_a_shell "$(pgrep -P "$APP" -c bash)" 1
kill "$APP" 2>/dev/null
exit "$FAILED"
