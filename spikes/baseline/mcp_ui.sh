#!/bin/bash
# MCP server with real X11 input: a real `duskterm mcp` client lists panes and runs a command
# the user approves in the palette.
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
printf 'version = 1\n[modules]\nmcp-server = true\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!; window; sleep 1
SOCK="$XDG_RUNTIME_DIR/duskterm/mcp.sock"
[ -S "$SOCK" ]; check socket_listens "$?" 0
check socket_is_private "$(stat -c %a "$XDG_RUNTIME_DIR/duskterm")" 700
INIT='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}'
printf '%s\n%s\n%s\n' "$INIT" '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_panes","arguments":{}}}' \
  | timeout 10 duskterm mcp > $T/mcp1.txt
grep -q '"serverInfo":{"name":"duskterm"' $T/mcp1.txt; check mcp_initializes "$?" 0
PANE=$(grep -o '\\"id\\":\\"[0-9]*' $T/mcp1.txt | head -1 | grep -o '[0-9]*$')
[ -n "$PANE" ]; check mcp_lists_panes "$?" 0
# The command waits for approval: Deny is first, so Down then Enter approves.
printf '%s\n%s\n' "$INIT" "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"run_command\",\"arguments\":{\"pane\":\"$PANE\",\"command\":\"echo mcp-ok > /tmp/mcp.txt\"}}}" \
  | timeout 40 duskterm mcp > $T/mcp2.txt & CLIENT=$!
sleep 2; [ -d /out ] && import -window root /out/mcp-approval.png
key Down; key Return
wait $CLIENT
check approved_command_runs "$(cat /tmp/mcp.txt 2>/dev/null)" mcp-ok
grep -q '"id":3' $T/mcp2.txt; check mcp_reports_the_result "$?" 0
# A denied command never runs.
printf '%s\n%s\n' "$INIT" "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"run_command\",\"arguments\":{\"pane\":\"$PANE\",\"command\":\"echo bad > /tmp/denied.txt\"}}}" \
  | timeout 40 duskterm mcp > $T/mcp3.txt & CLIENT=$!
sleep 2; key Return
wait $CLIENT
[ -e /tmp/denied.txt ]; check denied_command_never_runs "$?" 1
kill -9 "$APP" 2>/dev/null; sleep 1
# A socket left by a crash is replaced on the next start.
duskterm >$T/app2.log 2>&1 & APP=$!; window; sleep 1.5
printf '%s\n' '{"jsonrpc":"2.0","id":9,"method":"ping"}' | timeout 10 duskterm mcp > $T/mcp4.txt
grep -q '"id":9' $T/mcp4.txt; check stale_socket_replaced "$?" 0
kill "$APP" 2>/dev/null
[ "$FAILED" -ne 0 ] && tail -5 $T/app.log
exit "$FAILED"
