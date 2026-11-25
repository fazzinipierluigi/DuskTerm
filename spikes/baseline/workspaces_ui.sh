#!/bin/bash
# Workspaces module with real X11 input: save the open tabs, reopen them later.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-ws DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_TABS=$T/tabs.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.5; }
palette() { key ctrl+shift+p; xdotool type --delay 20 "$1"; sleep 0.3; key Return; }
printf 'version = 1\n' > $DUSKTERM_CONFIG_DIR/config.toml
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 1
key ctrl+shift+t
check two_tabs "$(cat $T/tabs.txt)" 2
palette 'Workspaces: Save'; xdotool type --delay 20 'office'; key Return; sleep 0.5
check workspace_file "$(ls $DUSKTERM_CONFIG_DIR/workspaces/)" office.toml
key Escape; key ctrl+shift+w; sleep 0.5
check one_tab_left "$(cat $T/tabs.txt)" 1
palette 'Workspaces: Open'; sleep 0.3; key Return; sleep 1
check workspace_reopened "$(cat $T/tabs.txt)" 3
[ "$FAILED" -ne 0 ] && tail -5 $T/app.log
kill $APP 2>/dev/null
exit $FAILED
