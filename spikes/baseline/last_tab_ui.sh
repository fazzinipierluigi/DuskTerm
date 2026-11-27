#!/bin/bash
# Tabby's "Last tab closes window" with real X11 input: the window closes only with its last tab
# of any kind. An open Settings tab outlives the last terminal tab, however it closes (a shell
# that exits, the last pane of a split, the close-tab hotkey); closing Settings then ends the app.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1000x700 DUSKTERM_CONFIG_DIR=$T/dt-last DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_TABS=$T/tabs.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.5; }
run() { xdotool type --delay 15 "$1"; xdotool key Return; sleep 0.4; }
start() {
  printf 'version = 1\n' > $DUSKTERM_CONFIG_DIR/config.toml
  rm -f $DUSKTERM_CONFIG_DIR/session.json $T/tabs.txt
  duskterm >$T/app.log 2>&1 & APP=$!
  for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
  xdotool windowfocus "$W"; sleep 1
}
alive() { kill -0 "$APP" 2>/dev/null && echo yes || echo no; }
title() { xdotool getwindowname "$W" 2>/dev/null; }
gone() { for _ in $(seq 1 30); do [ "$(alive)" = no ] && break; sleep 0.1; done; alive; }

# 1. The last pane of a split exits by itself while Settings is open.
start
key ctrl+shift+s
run 'exit'; sleep 1
run 'sleep 2; exit'
key ctrl+comma
sleep 3
check exit_keeps_app_with_settings "$(alive)" yes
check exit_shows_settings "$(title)" Settings
check exit_leaves_no_terminal_tab "$(cat $T/tabs.txt)" 0
[ -d /out ] && import -window root /out/settings-only.png
key Escape
check closing_settings_ends_app "$(gone)" no

# 2. The close-tab hotkey on the only terminal tab, with Settings open beside it.
start
key ctrl+comma
xdotool mousemove --window "$W" 120 19 click 1; sleep 0.5
check terminal_tab_selected "$( [ "$(title)" != Settings ] && echo yes)" yes
key ctrl+shift+w; sleep 1
check hotkey_keeps_app_with_settings "$(alive)" yes
check hotkey_shows_settings "$(title)" Settings
# Settings is now the last tab: closing it closes the window.
key Escape
check settings_last_closes_window "$(gone)" no

# 3. Without Settings the last terminal tab still closes the window.
start
key ctrl+shift+w
check last_terminal_tab_closes_window "$(gone)" no
check no_window_errors "$(grep -c 'window not found' $T/app.log)" 0

kill "$APP" 2>/dev/null
exit $FAILED
