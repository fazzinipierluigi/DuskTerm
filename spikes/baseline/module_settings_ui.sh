#!/bin/bash
# Module settings pages with real X11 input: a quick command, a highlight rule (added, then
# deleted) and the title control fields, saved to the config.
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
printf 'version = 1\n[modules]\nhighlight = true\ntitle-control = true\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!; window
printf 'version = 1\n[modules]\nhighlight = true\ntitle-control = true\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!; window
# Continuous logging: start from the palette, run a command, stop; the log file holds its output.
key ctrl+shift+p; xdotool type --delay 20 'Start logging the output'; sleep 0.3; key Return; sleep 0.8; key Escape
xdotool type --delay 20 'echo logged-hi'; key Return; sleep 1
key ctrl+shift+p; xdotool type --delay 20 'Stop logging the output'; sleep 0.3; key Return; sleep 0.8; key Escape
LOG=$(ls $DUSKTERM_CONFIG_DIR/logs/*.log 2>/dev/null | head -1)
check output_log_has_output "$(grep -c '^logged-hi' "$LOG" 2>/dev/null)" 1
check output_log_has_no_escapes "$(grep -c $'\x1b' "$LOG" 2>/dev/null)" 0
# A module's page shows only while the module is on: Highlight and Title control are turned on.
saved() { for _ in $(seq 1 25); do grep -q "$1" "$CONFIG" && return 0; sleep 0.2; done; return 1; }
answer() { xdotool type --delay 20 "$1"; sleep 0.4; key Return; sleep 0.4; }
key ctrl+comma; sleep 0.3
for _ in $(seq 1 20); do [ "$(selected)" = "Quick commands" ] && break; key Tab; done
check reached_quick_commands "$(selected)" "Quick commands"
key Return; sleep 0.4; answer 'deploy'; answer 'make deploy'; key Return
saved 'name = "deploy"'; check quick_command_added "$?" 0
grep -q 'text = "make deploy"' "$CONFIG"; check quick_command_text "$?" 0
grep -q 'run = false' "$CONFIG"; check quick_command_only_types "$?" 0
key Tab
check reached_highlight "$(selected)" "Highlight"
key Return; sleep 0.4; answer 'ERROR'; key Return; sleep 0.4; key Return
saved 'color = "#d9534f"'; check highlight_rule_added "$?" 0
# The rule is row 0; Enter asks, Cancel comes first, so Down then Enter deletes.
key Up; key Up; key Return; sleep 0.4; key Down; key Return; sleep 0.8
check highlight_rule_deleted "$(grep -c 'text = "ERROR"' "$CONFIG")" 0
key Tab
check reached_title_control "$(selected)" "Title control"
key Return; sleep 0.4; answer 'root@, admin@'
saved 'remove_prefix = \["root@", "admin@"\]'; check title_prefixes_saved "$?" 0
key Down; key Down; key Right
saved 'max_length = 5'; check title_max_length_steps "$?" 0
[ -d /out ] && import -window root /out/module-settings.png
kill "$APP" 2>/dev/null
exit "$FAILED"
