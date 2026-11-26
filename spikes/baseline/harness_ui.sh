#!/bin/bash
# AI harnesses module with real X11 input. No harness is installed and none is ever installed
# for real: a fake `claude` (prints the documented `--version` form, logs `mcp` arguments and the
# folder it was launched in) and a fake `npm` (logs its arguments) stand in. Waits poll the
# harness dump, the tab count and the fakes' logs.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-harness DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_TABS=$T/tabs.txt DUSKTERM_TEST_SCREEN=$T/screen.txt DUSKTERM_TEST_DUMP=$T/dump.txt
export DUSKTERM_TEST_HARNESS=$T/harness.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR" $T/bin $T/proj; chmod 700 "$XDG_RUNTIME_DIR"
fake() { cat > "$1"; chmod +x "$1"; }
fake $T/bin/claude <<'SH'
#!/bin/sh
case "$1" in
  --version) echo '2.1.211 (Claude Code)' ;;
  mcp) shift; echo "$@" >> /tmp/claude-mcp.log; PS1='claude-mcp-ok$ ' exec sh ;;
  *) echo "launch $(pwd) $*" >> /tmp/claude-launch.log; PS1='claude-ok$ ' exec sh ;;
esac
SH
fake $T/bin/npm <<'SH'
#!/bin/sh
echo "$@" >> /tmp/npm.log; PS1='npm-ok$ ' exec sh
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
printf 'version = 2\n[terminal]\ncursor_blink = false\n[modules]\nharness = true\n' > $CONFIG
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

[ "$FAILED" -ne 0 ] && { tail -5 $T/app.log; cat $T/harness.txt; tail -20 $T/screen.txt; }
kill $APP 2>/dev/null
exit $FAILED
