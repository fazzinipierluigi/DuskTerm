#!/bin/bash
# Screenshot of the SSH trust prompt when the host already has a trusted key of another type.
# Runs in duskterm-smoke: known_hosts gets a throwaway ECDSA key made here, the server offers Ed25519.
# From the repo root, with the flow build (test-hooks) and the SSH test server example:
#   docker run --rm --network none --cap-add=IPC_LOCK -v $PWD/target/flow/duskterm:/usr/local/bin/duskterm:ro \
#     -v $PWD/target/flow/examples/test_server:/usr/local/bin/test_server:ro \
#     -v $PWD/spikes/baseline/ssh_trust_notice_shot.sh:/s.sh:ro -v <out dir>:/out duskterm-smoke bash /s.sh
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=/tmp/run
export DT_PROBE_WINDOW=900x600 DUSKTERM_CONFIG_DIR=/tmp/dt-ssh DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1000x700x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
eval "$(dbus-daemon --session --fork --print-address=1 | sed 's/^/export DBUS_SESSION_BUS_ADDRESS=/')"
eval "$(echo -n test | gnome-keyring-daemon --unlock --components=secrets)"
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.6; }
printf 'version = 1\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2222\nuser = "dusk"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
ssh-keygen -q -t ecdsa -b 256 -N "" -C "" -f /tmp/other_key
printf '[127.0.0.1]:2222 %s\n' "$(cut -d' ' -f1,2 /tmp/other_key.pub)" > "$DUSKTERM_CONFIG_DIR/known_hosts"
test_server 2222 /tmp/ssh1.log /tmp/hostkey & sleep 0.5
duskterm >/tmp/app.log 2>&1 & window
key ctrl+shift+e; xdotool type --delay 15 'lab'; sleep 0.3; key Return; sleep 2
import -window root /out/ssh-trust-other-key-type.png
grep -c '^auth' /tmp/ssh1.log | sed 's/^/auth lines before trust: /'
tail -3 /tmp/app.log
