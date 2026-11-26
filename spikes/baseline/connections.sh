#!/bin/bash
# Telnet and serial profiles with real X11 input. Needs the telnet_server example.
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=/tmp/run
export DT_PROBE_WINDOW=900x600 DUSKTERM_CONFIG_DIR=/tmp/dt-conn DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.6; }
# Clicks a connection toolbar button by name, from the positions the app writes to DUSKTERM_TEST_BAR.
bar_click() {
  local at; at=$(grep "^$1 " /tmp/bar.txt | tail -1 | awk '{printf "%.0f %.0f", $2, $3}')
  [ -n "$at" ] || { echo "bar_click: no $1 button"; return; }
  xdotool mousemove --window "$W" $at click 1; sleep 0.8
}
# Opens the tab menu of the second tab (the profile's, after the start shell) and picks the line at index $1 (Tabby's order).
tab_menu_pick() { xdotool mousemove --window "$W" 300 19 click 3; sleep 0.5; for _ in $(seq 1 "$1"); do key Down; done; key Return; }

# --- Telnet, as Tabby: login scripts, reconnect on a key, restore ---
printf 'version = 1\n[[profiles]]\nid = "router"\nname = "router box"\n[profiles.telnet]\nhost = "127.0.0.1"\nport = 2323\n[[profiles.telnet.login_scripts]]\nexpect = "login:"\nsend = "dusk"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
telnet_server 2323 /tmp/tel.log & SRV=$!; sleep 0.5
duskterm >/tmp/app.log 2>&1 & APP=$!; window
key ctrl+shift+e; xdotool type --delay 15 'router'; sleep 0.3; key Return; sleep 1.5
check telnet_connects "$(grep -c '^connect' /tmp/tel.log)" 1
check telnet_tab_named_after_profile "$(xdotool getwindowname "$W")" "router box"
grep -q '^data:dusk\\n$' /tmp/tel.log; check telnet_runs_login_scripts "$?" 0
xdotool type --delay 15 'zq'; sleep 0.5
grep -q '^data:z' /tmp/tel.log; check telnet_input_reaches_server "$?" 0
kill "$SRV"; sleep 1
telnet_server 2323 /tmp/tel.log & SRV=$!; sleep 0.5
key space; sleep 1.5
check telnet_key_press_reconnects "$(grep -c '^connect' /tmp/tel.log)" 2
# Tabby's tab menu "Reconnect" (after Close..., Rename, Duplicate, Color, Disconnect) on an open session.
tab_menu_pick 8; sleep 1.5
check telnet_menu_reconnects "$(grep -c '^connect' /tmp/tel.log)" 3
xdotool type --delay 15 'mq'; sleep 0.8
grep -q '^data:m' /tmp/tel.log; check telnet_menu_reconnect_keeps_session "$?" 0
sleep 1; kill "$APP"; sleep 0.8
duskterm >/tmp/app.log 2>&1 & APP=$!; window; sleep 1.5
check telnet_restore_reconnects "$(grep -c '^connect' /tmp/tel.log)" 4
kill "$APP" "$SRV" 2>/dev/null; sleep 0.5

# --- Serial, on a pseudo-terminal standing in for a device ---
serial_device /tmp/serial.path /tmp/ser.log & DEV=$!
for _ in $(seq 1 50); do [ -s /tmp/serial.path ] && break; sleep 0.1; done
PORT=$(cat /tmp/serial.path)
printf 'version = 1\n[[profiles]]\nid = "board"\nname = "dev board"\n[profiles.serial]\nport = "%s"\nbaud = 115200\n[[profiles.serial.login_scripts]]\nexpect = "login:"\nsend = "dusk"\n' "$PORT" > "$DUSKTERM_CONFIG_DIR/config.toml"
rm -f "$DUSKTERM_CONFIG_DIR/session.toml"
rm -f /tmp/bar.txt /tmp/screen.txt
DUSKTERM_TEST_BAR=/tmp/bar.txt DUSKTERM_TEST_SCREEN=/tmp/screen.txt duskterm >/tmp/app.log 2>&1 & APP=$!; window
key ctrl+shift+e; xdotool type --delay 15 'dev board'; sleep 0.3; key Return; sleep 1.5
grep -q '^data:dusk' /tmp/ser.log; check serial_runs_login_scripts "$?" 0
xdotool type --delay 15 'zq'; key Return; sleep 0.8
grep -q '^data:z' /tmp/ser.log; check serial_input_reaches_device "$?" 0
# Tabby's serial toolbar: Disconnect closes the port by hand, nothing reconnects on its own; Connect opens it again.
bar_click Disconnect; sleep 2.5
check serial_disconnect_stays_closed "$(grep -c 'Port opened' /tmp/screen.txt)" 1
grep -q '^Connect ' /tmp/bar.txt; check serial_bar_offers_connect "$?" 0
bar_click Connect; sleep 1.5
check serial_connect_reopens "$(grep -c 'Port opened' /tmp/screen.txt)" 2
xdotool type --delay 15 'yq'; key Return; sleep 0.8
grep -q '^data:y' /tmp/ser.log; check serial_connect_input_reaches_device "$?" 0
kill "$APP" "$DEV" 2>/dev/null; sleep 0.5

# --- Serial in Tabby's hex input mode: a line of hex values is sent as bytes on Enter ---
rm -f /tmp/serial.path
serial_device /tmp/serial.path /tmp/ser-hex.log & DEV=$!
for _ in $(seq 1 50); do [ -s /tmp/serial.path ] && break; sleep 0.1; done
PORT=$(cat /tmp/serial.path)
printf 'version = 1\n[[profiles]]\nid = "hexboard"\nname = "hex board"\n[profiles.serial]\nport = "%s"\nbaud = 115200\ninput_mode = "readline-hex"\n' "$PORT" > "$DUSKTERM_CONFIG_DIR/config.toml"
rm -f "$DUSKTERM_CONFIG_DIR/session.toml"
duskterm >/tmp/app.log 2>&1 & APP=$!; window
key ctrl+shift+e; xdotool type --delay 15 'hex board'; sleep 0.3; key Return; sleep 1.5
xdotool type --delay 15 '41 42'; sleep 0.5
# The device's own "login: " comes back as a pty echo before the port is opened; ignore it.
check serial_readline_holds_the_line "$(grep '^data:' /tmp/ser-hex.log | grep -vc '^data:login: $')" 0
key Return; sleep 0.8
grep -q '^data:AB$' /tmp/ser-hex.log; check serial_hex_input_sends_bytes "$?" 0
kill "$APP" "$DEV" 2>/dev/null; sleep 0.5

# --- Serial unplugged and plugged back: the default profile reconnects, the pending line sent once ---
plug() {
  rm -f /tmp/serial.path
  serial_device /tmp/serial.path /tmp/ser-re.log & DEV=$!
  for _ in $(seq 1 50); do [ -s /tmp/serial.path ] && break; sleep 0.1; done
  ln -sfn "$(cat /tmp/serial.path)" /tmp/ttyDUSK
}
plug
printf 'version = 1\n[[profiles]]\nid = "reboard"\nname = "re board"\n[profiles.serial]\nport = "/tmp/ttyDUSK"\nbaud = 115200\ninput_mode = "readline"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
rm -f "$DUSKTERM_CONFIG_DIR/session.toml"
DUSKTERM_TEST_SCREEN=/tmp/screen.txt duskterm >/tmp/app.log 2>&1 & APP=$!; window
key ctrl+shift+e; xdotool type --delay 15 're board'; sleep 0.3; key Return; sleep 1.5
check serial_port_opened "$(grep -c 'Port opened' /tmp/screen.txt)" 1
xdotool type --delay 15 'ab'; sleep 0.5
kill "$DEV"; rm -f /tmp/ttyDUSK; sleep 1.5
grep -q 'Reconnecting in 1 s' /tmp/screen.txt; check serial_waits_to_reconnect "$?" 0
plug
for _ in $(seq 1 80); do [ "$(grep -c 'Port opened' /tmp/screen.txt)" = 2 ] && break; sleep 0.1; done
check serial_reconnects_after_replug "$(grep -c 'Port opened' /tmp/screen.txt)" 2
sleep 0.8; key Return; sleep 0.8
check serial_pending_line_sent_once "$(grep -c '^data:ab' /tmp/ser-re.log)" 1
kill "$APP" "$DEV" 2>/dev/null

[ "$FAILED" -ne 0 ] && { tail -5 /tmp/app.log; tail -15 /tmp/screen.txt; }
exit "$FAILED"
