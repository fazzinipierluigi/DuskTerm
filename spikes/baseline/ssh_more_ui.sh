#!/bin/bash
# SSH jump hosts and X11 forwarding with real X11 input. Waits poll the servers' logs, so a busy
# machine slows the flow down instead of failing it. Needs the test server.
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=/tmp/run
export DT_PROBE_WINDOW=900x600 DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
eval "$(dbus-daemon --session --fork --print-address=1 | sed 's/^/export DBUS_SESSION_BUS_ADDRESS=/')"
eval "$(echo -n test | gnome-keyring-daemon --unlock --components=secrets)"
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.6; }
# Waits up to 15 s for `count` lines matching `pattern` in `file`.
wait_for() { for _ in $(seq 1 75); do [ "$(grep -c "$2" "$1" 2>/dev/null)" -ge "$3" ] && return; sleep 0.2; done; }
# Waits for the app's overlay (a trust or password prompt) to take the keyboard.
settle() { sleep 1.5; }

# --- Jump host, as Tabby: the bastion's key and password first, then the target's, through it ---
export DUSKTERM_CONFIG_DIR=/tmp/dt-jump; mkdir -p "$DUSKTERM_CONFIG_DIR"
printf 'version = 1\n[[profiles]]\nid = "bastion"\nname = "bastion"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2230\nuser = "dusk"\n[[profiles]]\nid = "inner"\nname = "inner box"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2231\nuser = "dusk"\njump_host = "bastion"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
test_server 2230 /tmp/ssh-jump.log /tmp/hostkey-jump & J=$!
test_server 2231 /tmp/ssh-inner.log /tmp/hostkey-inner & SRV=$!; sleep 0.5
duskterm >/tmp/app.log 2>&1 & APP=$!; window
key ctrl+shift+e; xdotool type --delay 15 'inner'; sleep 0.3; key Return; settle
key Down; key Return; settle                                       # trust the bastion
xdotool type --delay 15 'pw'; key Return
wait_for /tmp/ssh-jump.log '^direct-tcpip' 1; settle                # the target is probed through it
check jump_host_logs_in_first "$(grep -c '^auth' /tmp/ssh-jump.log)" 1
key Down; key Return; settle                                       # trust the target
xdotool type --delay 15 'pw'; key Return
wait_for /tmp/ssh-inner.log '^auth' 1
check target_reached_through_jump "$(grep -c '^direct-tcpip 127.0.0.1:2231' /tmp/ssh-jump.log)" 2
check target_logs_in_through_jump "$(grep -c '^auth' /tmp/ssh-inner.log)" 1
check both_keys_trusted "$(grep -c 'SHA256:' "$DUSKTERM_CONFIG_DIR/known_hosts")" 2
kill "$APP" "$SRV" "$J" 2>/dev/null; sleep 0.5

# --- X11 forwarding, as Tabby's x11: an X client on the server reaches this display (Xvfb) ---
export DUSKTERM_CONFIG_DIR=/tmp/dt-x11; mkdir -p "$DUSKTERM_CONFIG_DIR"
printf 'version = 1\n[ssh]\nverify_host_keys = false\n[[profiles]]\nid = "x"\nname = "x box"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2232\nuser = "dusk"\nx11 = true\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
test_server 2232 /tmp/ssh-x11.log & SRV=$!; sleep 0.5
duskterm >/tmp/app.log 2>&1 & APP=$!; window
key ctrl+shift+e; xdotool type --delay 15 'x box'; sleep 0.3; key Return; settle
xdotool type --delay 15 'pw'; key Return
wait_for /tmp/ssh-x11.log '^x11-reply' 1
check x11_requested "$(grep -c '^x11-req' /tmp/ssh-x11.log)" 1
check x11_client_reaches_the_display "$(grep -c '^x11-reply 1' /tmp/ssh-x11.log)" 1
kill "$APP" "$SRV" 2>/dev/null; sleep 0.5

# --- Keyboard-interactive, as Tabby's prompt: the password, then the server's own code prompt ---
export DUSKTERM_CONFIG_DIR=/tmp/dt-otp; mkdir -p "$DUSKTERM_CONFIG_DIR"
printf 'version = 1\n[ssh]\nverify_host_keys = false\n[[profiles]]\nid = "o"\nname = "otp box"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2233\nuser = "otp"\n[[profiles]]\nid = "i"\nname = "interactive box"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2233\nuser = "otp"\nauth = "keyboard_interactive"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
test_server 2233 /tmp/ssh-otp.log & SRV=$!; sleep 0.5
duskterm >/tmp/app.log 2>&1 & APP=$!; window
key ctrl+shift+e; xdotool type --delay 15 'otp box'; sleep 0.3; key Return; settle
xdotool type --delay 15 'pw'; key Return; settle                   # DuskTerm's password prompt
xdotool type --delay 15 '123456'; key Return                       # the server's code prompt
wait_for /tmp/ssh-otp.log '^auth-otp' 1
check otp_code_prompt_logs_in "$(grep -c '^auth-otp' /tmp/ssh-otp.log)" 1
key ctrl+shift+e; xdotool type --delay 15 'interactive box'; sleep 0.3; key Return; settle
xdotool type --delay 15 'pw'; key Return; settle                   # the server's password prompt
xdotool type --delay 15 '123456'; key Return
wait_for /tmp/ssh-otp.log '^auth-otp' 2
check interactive_method_asks_server_prompts "$(grep -c '^auth-otp' /tmp/ssh-otp.log)" 2
kill "$APP" "$SRV" 2>/dev/null
[ "$FAILED" -ne 0 ] && tail -5 /tmp/app.log
exit "$FAILED"
