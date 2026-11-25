#!/bin/bash
# AI chat without shell integration: the command runs with a marker line (fake_provider, no network).
# explain the last error, propose a fix, approve it, run it, verify. Needs the fake_provider example.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-ai DUSKTERM_TEST_AI_DUMP=$T/ai.txt DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
wait_for() { for _ in $(seq 1 100); do grep -q "$1" $T/ai.txt 2>/dev/null && return 0; sleep 0.2; done; return 1; }
fake_provider 8099 'mkdir -p /tmp/missing-dir' & SRV=$!; sleep 0.3
cat > $DUSKTERM_CONFIG_DIR/config.toml <<'TOML'
version = 1
[modules]
ai = true
[module_settings.ai]
provider = "openai"
base_url = "http://127.0.0.1:8099/v1"
model = "fake-model"
TOML
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 1.5
xdotool type --delay 20 'ls /tmp/missing-dir'; key Return; sleep 1
key ctrl+shift+p; xdotool type --delay 20 'Explain the last error'; sleep 0.3; key Return
wait_for '^approval: '; check approval_asked "$(sed -n 's/^approval: //p' $T/ai.txt)" "mkdir -p /tmp/missing-dir"
check not_run_before_approval "$(test -d /tmp/missing-dir && echo yes || echo no)" no
[ -d /out ] && import -window root /out/ai-approval.png
key Return
wait_for 'Fixed and verified'; check model_verified "$(grep -c 'Fixed and verified' $T/ai.txt)" 1
check command_ran_after_approval "$(test -d /tmp/missing-dir && echo yes || echo no)" yes
check audit_logged "$(grep -c 'mkdir' $DUSKTERM_CONFIG_DIR/ai-audit.log 2>/dev/null)" 1
[ -d /out ] && import -window root /out/ai-done.png
[ "$FAILED" -ne 0 ] && { cat $T/ai.txt; tail -5 $T/app.log; cat $DUSKTERM_CONFIG_DIR/ai-audit.log 2>/dev/null | tail -3; }
kill "$APP" "$SRV" 2>/dev/null
exit $FAILED
