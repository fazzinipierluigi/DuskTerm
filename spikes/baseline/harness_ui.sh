#!/bin/bash
# AI harnesses module with real X11 input. No harness is installed and none is ever installed
# for real: a fake `claude` (prints the documented `--version` form, logs `mcp` arguments and the
# folder it was launched in) and a fake `npm` (logs its arguments) stand in. Waits poll the
# harness dump, the tab count and the fakes' logs. A `fakeharness` script prints OSC 777 and
# passes payloads recorded from the official docs to `duskterm harness-event`; no AI provider is
# ever called.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-harness DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_TABS=$T/tabs.txt DUSKTERM_TEST_SCREEN=$T/screen.txt DUSKTERM_TEST_DUMP=$T/dump.txt
export DUSKTERM_TEST_HARNESS=$T/harness.txt DUSKTERM_TEST_NOTICES=$T/notices.txt DUSKTERM_TEST_STATS=$T/stats.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR" $T/bin $T/proj; chmod 700 "$XDG_RUNTIME_DIR"
fake() { cat > "$1"; chmod +x "$1"; }
fake $T/bin/claude <<'SH'
#!/bin/sh
case "$1" in
  --version) echo '2.1.211 (Claude Code)' ;;
  mcp) shift; echo "$@" >> /tmp/claude-mcp.log; PS1='claude-mcp-ok$ ' exec sh ;;
  *) echo "launch $(pwd) $*" >> /tmp/claude-launch.log
     # Field 19 of /proc/<pid>/stat is the niceness.
     echo "nice=$(cut -d' ' -f19 /proc/$$/stat) cache=$NODE_COMPILE_CACHE npm=$npm_config_cache tmp=$TMPDIR" >> /tmp/claude-accel.log
     PS1='claude-ok$ ' exec sh ;;
esac
SH
fake $T/bin/npm <<'SH'
#!/bin/sh
echo "$@" >> /tmp/npm.log; PS1='npm-ok$ ' exec sh
SH
# Payloads as code.claude.com/docs/en/statusline and /hooks document them.
cat > $T/statusline.json <<'JSON'
{"session_id":"abc123...","model":{"id":"claude-opus-5-5","display_name":"Opus"},"version":"2.1.90","cost":{"total_cost_usd":0.01234,"total_duration_ms":45000},"context_window":{"total_input_tokens":15500,"total_output_tokens":1200,"context_window_size":200000}}
JSON
cat > $T/notification.json <<'JSON'
{"session_id":"abc123","transcript_path":"/tmp/t.jsonl","cwd":"/tmp","hook_event_name":"Notification","message":"Claude needs your permission","notification_type":"permission_prompt"}
JSON
fake $T/bin/fakeharness <<'SH'
#!/bin/sh
printf '\033]777;notify;Fake harness;Build finished\033\\'
echo "pane=$DUSKTERM_PANE"
duskterm harness-event --harness claude-code < /tmp/statusline.json; echo "statusline-exit=$?"
duskterm harness-event --harness claude-code < /tmp/notification.json; echo "notification-exit=$?"
duskterm harness-event --harness codex '{"type":"agent-turn-complete","last-assistant-message":"Codex done"}'; echo "codex-exit=$?"
SH
export PATH=$T/bin:$PATH
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.5; }
palette() { key ctrl+shift+p; xdotool type --delay 20 "$1"; sleep 0.4; key Return; sleep 0.8; }
pick() { xdotool type --delay 20 "$1"; sleep 0.4; key Return; sleep 0.8; }
# Waits up to 20 s for `file` to hold `pattern`; 0 when it does.
wait_in() { for _ in $(seq 1 100); do grep -qF -- "$2" "$1" 2>/dev/null && return 0; sleep 0.2; done; return 1; }
wait_tabs() { for _ in $(seq 1 50); do [ "$(cat $T/tabs.txt 2>/dev/null)" = "$1" ] && break; sleep 0.2; done; cat $T/tabs.txt 2>/dev/null; }
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
printf 'version = 2\n[terminal]\ncursor_blink = false\n[modules]\nharness = true\nstats = true\n[module_settings.stats]\nside = "bottom"\ninterval_s = 1\nitems = [{metric = "harness_tokens"}, {metric = "harness_cost"}, {metric = "process_cpu"}, {metric = "process_ram"}, {metric = "process_net"}]\n' > $CONFIG
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 1

# --- The list: Claude Code with its version, the others not installed ---
palette 'AI harnesses: Manage'
wait_in $T/harness.txt 'harness claude-code|Claude Code|2.1.211 · /tmp/bin/claude'; check claude_version_listed "$?" 0
wait_in $T/harness.txt 'harness gemini|Gemini CLI|Not installed'; check gemini_not_installed "$?" 0
wait_in $T/harness.txt 'harness deepseek|DeepSeek Harness|Not installed'; check deepseek_listed "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/harness-list.png

# --- Install Gemini CLI with npm: the card shows the exact command, nothing runs before Run ---
pick 'Gemini'
wait_in $T/harness.txt 'action install:gemini:0|Install: npm install -g @google/gemini-cli|'; check install_row "$?" 0
wait_in $T/harness.txt 'action connect:gemini|Connect to DuskTerm|'; check connect_row "$?" 0
pick 'npm install'
wait_in $T/harness.txt 'card Install Gemini CLI? npm install -g @google/gemini-cli'; check install_card "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/harness-install-card.png
check nothing_ran_before_confirm "$(cat /tmp/npm.log 2>/dev/null | wc -l)" 0
check no_tab_before_confirm "$(cat $T/tabs.txt 2>/dev/null)" 1
# Cancel is highlighted first: Enter refuses.
key Return
wait_in $T/harness.txt 'cancelled'; check enter_cancels "$?" 0
check cancel_runs_nothing "$(cat /tmp/npm.log 2>/dev/null | wc -l)" 0
palette 'AI harnesses: Manage'; pick 'Gemini'; pick 'npm install'
wait_in $T/harness.txt 'card Install Gemini CLI?'
key Left; key Return
wait_in /tmp/npm.log 'install -g @google/gemini-cli'; check npm_received "$(cat /tmp/npm.log 2>/dev/null)" "install -g @google/gemini-cli"
check install_tab_opened "$(wait_tabs 2)" 2
wait_in $T/screen.txt 'npm-ok$'; check install_tab_runs "$?" 0

# --- Launch profile: runs in the focused tab's folder ---
xdotool type --delay 15 "printf '\\033]7;file://localhost/tmp/proj\\007'"; key Return; sleep 0.5
key ctrl+shift+e; xdotool type --delay 20 'Claude Code'; sleep 0.8
wait_in $T/dump.txt 'AI harnesses|Claude Code'; check selector_lists_harness "$?" 0
check selector_has_no_missing_harness "$(grep -c 'AI harnesses|Gemini CLI' $T/dump.txt)" 0
key Return; sleep 1
wait_in /tmp/claude-launch.log 'launch'; check launch_cwd "$(cat /tmp/claude-launch.log 2>/dev/null)" "launch /tmp/proj "
check launch_tab_opened "$(wait_tabs 3)" 3
wait_in $T/screen.txt 'claude-ok$'; check launched_prompt "$?" 0

# --- Connect to DuskTerm: the card warns that the MCP server is off and turns it on ---
palette 'AI harnesses: Manage'; pick 'Claude Code'
wait_in $T/harness.txt 'action launch:claude-code|Launch|'; check launch_row "$?" 0
wait_in $T/harness.txt 'action update:claude-code:0|Update: claude update|'; check update_row "$?" 0
pick 'Connect to'
wait_in $T/harness.txt 'card Connect Claude Code to DuskTerm? claude mcp add duskterm -- /usr/local/bin/duskterm mcp server=false'; check connect_card "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/harness-connect-card.png
check connect_nothing_before_confirm "$(cat /tmp/claude-mcp.log 2>/dev/null | wc -l)" 0
# Run in a new tab is the first button; Cancel is highlighted.
key Right; key Return
wait_in /tmp/claude-mcp.log 'add'; check mcp_add_arguments "$(cat /tmp/claude-mcp.log 2>/dev/null)" "add duskterm -- /usr/local/bin/duskterm mcp"
wait_in $T/harness.txt 'mcp-server on'; check server_turned_on "$?" 0
for _ in $(seq 1 25); do grep -q 'mcp-server = true' $CONFIG && break; sleep 0.2; done
check server_saved "$(grep -c 'mcp-server = true' $CONFIG)" 1
check connect_tab_opened "$(wait_tabs 4)" 4

# --- Copy: the command goes to the clipboard, nothing runs ---
palette 'AI harnesses: Manage'; pick 'Claude Code'; pick 'Connect to'
wait_in $T/harness.txt 'server=true'; check card_sees_server_on "$?" 0
key Right; key Right; key Return
wait_in $T/harness.txt 'copied claude mcp add duskterm -- /usr/local/bin/duskterm mcp'; check copied "$?" 0
check copy_runs_nothing "$(wc -l < /tmp/claude-mcp.log)" 1
key Escape
# The image has no clipboard tool: paste into the focused shell, then read the screen.
xdotool type --delay 15 'echo PASTED:'; key ctrl+shift+v
wait_in $T/screen.txt 'PASTED:claude mcp add duskterm -- /usr/local/bin/duskterm mcp'; check clipboard "$?" 0
key ctrl+u

# --- Hooks: the card shows the settings snippet, Copy only ---
palette 'AI harnesses: Manage'; pick 'Claude Code'
wait_in $T/harness.txt 'action hooks:claude-code|Send events to DuskTerm|'; check hooks_row "$?" 0
pick 'Send events'
wait_in $T/harness.txt "card Send Claude Code's events to DuskTerm? ~/.claude/settings.json server=true"; check hooks_card "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/harness-hooks-card.png
key Left; key Return
wait_in $T/harness.txt 'copied {'; check hooks_copied "$?" 0
grep -q '"command": "/usr/local/bin/duskterm harness-event --harness claude-code"' $T/harness.txt; check hooks_snippet_command "$?" 0
key Escape

# --- A fake harness: OSC 777 and hook payloads become notices and the tokens item ---
xdotool type --delay 15 'fakeharness'; key Return
wait_in $T/notices.txt 'notice Fake harness|Build finished'; check osc777_notice "$?" 0
wait_in $T/screen.txt 'codex-exit=0'; check forwarder_exits "$(grep -c -- '-exit=0' $T/screen.txt)" 3
grep -Eq 'pane=[0-9]+' $T/screen.txt; check pane_id_exported "$?" 0
PANE=$(grep -Eo 'pane=[0-9]+' $T/screen.txt | tail -1 | cut -d= -f2)
wait_in $T/harness.txt "event claude-code pane=$PANE [Usage"; check event_reached_pane "$?" 0
wait_in $T/notices.txt 'notice Claude Code|Claude needs your permission'; check hook_notice "$?" 0
wait_in $T/notices.txt 'notice Codex|Codex done'; check codex_notice "$?" 0
wait_in $T/stats.txt 'Tokens 16.7k'; check tokens_item "$?" 0
wait_in $T/stats.txt 'Cost $0.01'; check cost_item "$?" 0
# The last notice (Codex's) is still in the pane's corner.
[ -d /out ] && import -window root /out/harness-notice-stats.png
wait_in $T/stats.txt 'Proc RAM '; check process_ram_item "$(grep -c 'Proc RAM Not available' $T/stats.txt)" 0
grep -q 'Proc net Not available' $T/stats.txt; check process_net_not_available "$?" 0
palette 'AI harnesses: Session events'
wait_in $T/harness.txt 'panel Usage: 16700 tokens · $0.01 · Opus|Claude Code · Pane'; check panel_usage "$?" 0
wait_in $T/harness.txt 'panel Notification: Fake harness: Build finished|Terminal'; check panel_terminal_notice "$?" 0
wait_in $T/harness.txt 'panel Waiting for input: Claude needs your permission'; check panel_waiting "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/harness-events-panel.png
key Escape
# A payload for an undocumented harness is refused, never shown.
xdotool type --delay 15 "duskterm harness-event --harness pi '{}'; echo pi-exit=\$?"; key Return
wait_in $T/harness.txt 'event-error pi not available'; check pi_unavailable "$?" 0

# --- Acceleration: set on the profile, shown and confirmed before the first launch ---
palette 'AI harnesses: Manage'; pick 'Claude Code'; pick 'Acceleration'
wait_in $T/harness.txt 'accel accel-cpu:claude-code|CPU priority: Normal|'; check accel_rows "$?" 0
pick 'CPU priority'; wait_in $T/harness.txt 'CPU priority: Above normal'
pick 'CPU priority'; wait_in $T/harness.txt 'CPU priority: High'; check cpu_high "$?" 0
pick 'IO priority'; wait_in $T/harness.txt 'IO priority: On'; check io_on "$?" 0
pick 'Memory limit'; wait_in $T/harness.txt 'Memory limit: 2048 MiB'; check memory_2048 "$?" 0
pick 'Cache folders'; wait_in $T/harness.txt 'Cache folders: On'; check cache_on "$?" 0
key Escape
for _ in $(seq 1 25); do grep -q 'cpu_priority = "high"' $CONFIG && break; sleep 0.2; done
check accel_saved "$(grep -c 'cpu_priority = "high"' $CONFIG)" 1
rm -f /tmp/claude-launch.log /tmp/claude-accel.log
palette 'AI harnesses: Manage'; pick 'Claude Code'; pick 'Launch'
wait_in $T/harness.txt 'card Launch Claude Code with acceleration? wrapper=nice -n -5 ionice -c2 -n0 env=NODE_COMPILE_CACHE=/root/.cache/duskterm/harness/node-compile-cache'; check accel_card "$?" 0
grep -q 'Memory limit: not available' $T/harness.txt; check memory_note "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/harness-accel-card.png
check accel_nothing_before_confirm "$(cat /tmp/claude-launch.log 2>/dev/null | wc -l)" 0
key Left; key Return
wait_in /tmp/claude-accel.log 'nice='; check accel_cache_env "$(grep -c 'cache=/root/.cache/duskterm/harness/node-compile-cache npm=/root/.cache/duskterm/harness/npm tmp=/tmp/run/duskterm-harness-tmp' /tmp/claude-accel.log)" 1
NICE=$(sed -n 's/^nice=\([^ ]*\).*/\1/p' /tmp/claude-accel.log | tail -1)
wait_in $T/screen.txt 'claude-ok$'
# Docker drops CAP_SYS_NICE: nice prints its refusal and the harness runs at 0, never escalated.
if [ "$NICE" = "-5" ]; then check accel_nice "$NICE" "-5"; else check accel_nice_refused "$NICE/$(grep -c 'cannot set niceness' $T/screen.txt)" "0/1"; fi
echo "accel_nice_value: $NICE"
grep -q 'confirmed = true' $CONFIG; check accel_confirmed_saved "$?" 0
# The second launch asks nothing.
rm -f $T/harness.txt; palette 'AI harnesses: Manage'; pick 'Claude Code'; pick 'Launch'
wait_in /tmp/claude-accel.log 'nice=' ; sleep 1
check second_launch_no_card "$(grep -c 'card Launch' $T/harness.txt)" 0
check second_launch_ran "$(grep -c 'nice=' /tmp/claude-accel.log)" 2

# --- DeepSeek Harness on PATH: its undocumented actions are "not available" ---
fake $T/bin/dsh <<'SH'
#!/bin/sh
[ "$1" = --version ] && echo '0.2.3-alpha.2'
SH
palette 'AI harnesses: Manage'
wait_in $T/harness.txt 'harness deepseek|DeepSeek Harness|0.2.3-alpha.2 · /tmp/bin/dsh'; check deepseek_version "$?" 0
pick 'DeepSeek'
wait_in $T/harness.txt 'action |Connect to DuskTerm: not available|'; check deepseek_connect_unavailable "$?" 0
wait_in $T/harness.txt 'action |Update: not available|'; check deepseek_update_unavailable "$?" 0
key Escape

# --- The settings page reads the versions when it opens ---
key ctrl+comma; sleep 0.3
for _ in $(seq 1 40); do [ "$(sed -n 's/^selected=//p' $T/dump.txt)" = "AI harnesses" ] && break; key Tab; done
check reached_page "$(sed -n 's/^selected=//p' $T/dump.txt)" "AI harnesses"
wait_in $T/harness.txt 'page claude-code|2.1.211 · /tmp/bin/claude'; check page_version "$?" 0
wait_in $T/harness.txt 'page codex|Not installed'; check page_not_installed "$?" 0
sleep 0.8; [ -d /out ] && import -window root /out/harness-settings.png
rm -f $T/harness.txt
key Return
wait_in $T/harness.txt 'action launch:claude-code|Launch|'; check page_opens_actions "$?" 0

[ "$FAILED" -ne 0 ] && { tail -5 $T/app.log; cat $T/harness.txt $T/notices.txt $T/stats.txt; tail -20 $T/screen.txt; }
kill $APP 2>/dev/null
exit $FAILED
