#!/bin/bash
# SSH profile flow with real X11 input. Needs a binary built with the `ssh` feature and the test server.
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=/tmp/run
export DT_PROBE_WINDOW=900x600 DUSKTERM_CONFIG_DIR=/tmp/dt-ssh DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.6; }
open_profile() { key ctrl+shift+e; xdotool type --delay 15 'lab'; sleep 0.3; key Return; sleep 0.8; }
printf 'version = 1\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2222\nuser = "dusk"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
test_server 2222 /tmp/ssh1.log /tmp/hostkey & SRV=$!; sleep 0.5
duskterm >/tmp/app.log 2>&1 & APP=$!; window
open_profile
check unknown_key_sends_no_credentials "$(grep -c '^auth' /tmp/ssh1.log)" 0
key Escape; sleep 0.3
[ -e "$DUSKTERM_CONFIG_DIR/known_hosts" ]; check cancel_does_not_trust "$?" 1
open_profile
key Return; sleep 0.3
[ -e "$DUSKTERM_CONFIG_DIR/known_hosts" ]; check enter_alone_does_not_trust "$?" 1
open_profile
key Down; key Return
xdotool type --delay 15 'pw'; sleep 0.2; key Return; sleep 1
grep -q ' SHA256:' "$DUSKTERM_CONFIG_DIR/known_hosts"; check key_trusted "$?" 0
check password_authenticates "$(grep -c '^auth' /tmp/ssh1.log)" 1
xdotool type --delay 15 'hello'; sleep 0.5
grep -q '^data:o' /tmp/ssh1.log; check input_reaches_server "$?" 0
grep -rqs 'pw' "$DUSKTERM_CONFIG_DIR/config.toml" "$DUSKTERM_CONFIG_DIR/known_hosts"; check password_not_stored "$?" 1
# --- restore and reconnect, as Tabby ---
sleep 1; kill "$APP"; sleep 0.8
duskterm >/tmp/app.log 2>&1 & APP=$!; window; sleep 1.5
# The key is known, so only the password is asked for the restored SSH tab.
xdotool type --delay 15 'pw'; sleep 0.2; key Return; sleep 1
check restore_reconnects_ssh "$(grep -c '^auth' /tmp/ssh1.log)" 2
check restore_opens_no_extra_shell "$(pgrep -P "$APP" -c bash)" 1
kill "$SRV"; sleep 1
test_server 2222 /tmp/ssh1.log /tmp/hostkey & SRV=$!; sleep 0.5
key space; sleep 1
xdotool type --delay 15 'pw'; sleep 0.2; key Return; sleep 1
check key_press_reconnects "$(grep -c '^auth' /tmp/ssh1.log)" 3
kill "$SRV"; sleep 0.5
test_server 2222 /tmp/ssh2.log & SRV=$!; sleep 0.5
key ctrl+shift+t
open_profile
key Return; sleep 0.5
xdotool type --delay 15 'pw'; key Return; sleep 0.8
check changed_key_sends_no_credentials "$(grep -c '^auth' /tmp/ssh2.log)" 0
kill "$APP" "$SRV" 2>/dev/null
[ "$FAILED" -ne 0 ] && tail -5 /tmp/app.log
exit "$FAILED"
