#!/bin/bash
# SSH agent login with real X11 input, as Tabby's Auto: the agent's key first, then the password
# when the server rejects it. Needs ssh-agent and the test server.
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=/tmp/run
export DT_PROBE_WINDOW=900x600 DUSKTERM_CONFIG_DIR=/tmp/dt-agent DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.6; }
open_profile() { key ctrl+shift+e; xdotool type --delay 15 "$1"; sleep 0.3; key Return; sleep 1.5; }
eval "$(ssh-agent -s)" >/dev/null
ssh-keygen -q -t ed25519 -N '' -f /tmp/agent-key; ssh-add -q /tmp/agent-key 2>/dev/null
# Two servers: 2222 accepts the agent's key, 2223 knows no key.
DT_TEST_AUTHORIZED_KEY=/tmp/agent-key.pub test_server 2222 /tmp/ssh-a.log & A=$!
test_server 2223 /tmp/ssh-b.log & B=$!; sleep 0.5
printf 'version = 1\n[ssh]\nverify_host_keys = false\n[[profiles]]\nid = "a"\nname = "agent box"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2222\nuser = "dusk"\n[[profiles]]\nid = "b"\nname = "plain box"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2223\nuser = "dusk"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
duskterm >/tmp/app.log 2>&1 & APP=$!; window
open_profile 'agent box'
check agent_key_logs_in "$(grep -c '^auth-key$' /tmp/ssh-a.log)" 1
check agent_asks_no_password "$(grep -c '^auth$' /tmp/ssh-a.log)" 0
open_profile 'plain box'
xdotool type --delay 15 'pw'; sleep 0.2; key Return; sleep 1.5
check rejected_agent_falls_back_to_password "$(grep -c '^auth$' /tmp/ssh-b.log)" 1
kill "$APP" "$A" "$B" 2>/dev/null
[ "$FAILED" -ne 0 ] && tail -5 /tmp/app.log
exit "$FAILED"
