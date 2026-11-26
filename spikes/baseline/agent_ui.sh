#!/bin/bash
# SSH agent login with real X11 input, as Tabby's Auto: the agent's key first, then the password
# when the server rejects it: the saved one first, then a prompt. Jump hosts too. Needs ssh-agent,
# the test server and the test keychain (run the container with --cap-add=IPC_LOCK).
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=/tmp/run
export DT_PROBE_WINDOW=900x600 DUSKTERM_CONFIG_DIR=/tmp/dt-agent DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
eval "$(dbus-daemon --session --fork --print-address=1 | sed 's/^/export DBUS_SESSION_BUS_ADDRESS=/')"
eval "$(echo -n test | gnome-keyring-daemon --unlock --components=secrets)"
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.6; }
open_profile() { key ctrl+shift+e; xdotool type --delay 15 "$1"; sleep 0.3; key Return; sleep 1.5; }
# Waits up to 15 s for `count` lines matching `pattern` in `file`.
wait_for() { for _ in $(seq 1 75); do [ "$(grep -c "$2" "$1" 2>/dev/null)" -ge "$3" ] && return; sleep 0.2; done; }
eval "$(ssh-agent -s)" >/dev/null
ssh-keygen -q -t ed25519 -N '' -f /tmp/agent-key; ssh-add -q /tmp/agent-key 2>/dev/null
# 2222 accepts the agent's key; 2223, 2224, 2225 and 2226 know no key.
DT_TEST_AUTHORIZED_KEY=/tmp/agent-key.pub test_server 2222 /tmp/ssh-a.log & A=$!
test_server 2223 /tmp/ssh-b.log & B=$!
test_server 2224 /tmp/ssh-c.log & C=$!
test_server 2225 /tmp/ssh-bastion.log & D=$!
test_server 2226 /tmp/ssh-inner.log & E=$!; sleep 0.5
profile() { printf '[[profiles]]\nid = "%s"\nname = "%s"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = %s\nuser = "dusk"\n%b' "$@"; }
{ printf 'version = 1\n[ssh]\nverify_host_keys = false\n'
  profile a 'agent box' 2222 ''; profile b 'plain box' 2223 ''; profile c 'saved box' 2224 ''
  profile bastion 'bastion' 2225 ''; profile inner 'inner box' 2226 'jump_host = "bastion"\n'
} > "$DUSKTERM_CONFIG_DIR/config.toml"
echo -n pw | secret-tool store --label=DuskTerm url ssh://dusk@127.0.0.1:2224 username dusk
duskterm >/tmp/app.log 2>&1 & APP=$!; window
open_profile 'agent box'
check agent_key_logs_in "$(grep -c '^auth-key$' /tmp/ssh-a.log)" 1
check agent_asks_no_password "$(grep -c '^auth$' /tmp/ssh-a.log)" 0
open_profile 'plain box'
xdotool type --delay 15 'pw'; sleep 0.2; key Return; sleep 1.5
check rejected_agent_falls_back_to_password "$(grep -c '^auth$' /tmp/ssh-b.log)" 1
# The agent's key refused and a saved password: it logs in with no prompt, as Tabby's Auto.
open_profile 'saved box'
wait_for /tmp/ssh-c.log '^auth$' 1
check rejected_agent_uses_saved_password "$(grep -c '^auth$' /tmp/ssh-c.log)" 1
[ "$(grep -c '^key-refused' /tmp/ssh-c.log)" -ge 1 ]; check agent_tried_before_saved_password "$?" 0
# A jump host that needs a password while an agent runs: asked once the agent's key is refused;
# the target's own retry goes through the same jump host without asking for it again.
open_profile 'inner box'
wait_for /tmp/ssh-bastion.log '^key-refused' 1; sleep 1.5
xdotool type --delay 15 'pw'; key Return                           # the bastion's password
wait_for /tmp/ssh-bastion.log '^direct-tcpip' 1; sleep 1.5
[ "$(grep -c '^auth$' /tmp/ssh-bastion.log)" -ge 1 ]; check jump_host_password_after_agent "$?" 0
wait_for /tmp/ssh-inner.log '^key-refused' 1; sleep 1.5
xdotool type --delay 15 'pw'; key Return                           # the target's password
wait_for /tmp/ssh-inner.log '^auth$' 1
# Had the bastion's password been asked again, this second 'pw' would have gone there.
check target_logs_in_through_jump "$(grep -c '^auth$' /tmp/ssh-inner.log)" 1
kill "$APP" "$A" "$B" "$C" "$D" "$E" 2>/dev/null
[ "$FAILED" -ne 0 ] && tail -5 /tmp/app.log
exit "$FAILED"
