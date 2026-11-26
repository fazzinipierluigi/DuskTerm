#!/bin/bash
# WASM plugins with real X11 input: an enabled plugin adds palette commands that type into
# the terminal; one that runs forever is stopped and the app keeps working.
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
# Heavy pages (previews, scheme lists) render slowly under llvmpipe: Tab until the section shows,
# then let the queued keys settle.
mkdir -p "$DUSKTERM_CONFIG_DIR/plugins/hello"
cp /fixtures/hello.wasm "$DUSKTERM_CONFIG_DIR/plugins/hello/plugin.wasm"
cp /fixtures/hello.toml "$DUSKTERM_CONFIG_DIR/plugins/hello/plugin.toml"
# Enabled, with both permissions granted: only granted permissions apply.
printf 'version = 1\n[modules]\n"plugin:hello" = true\n[module_settings."plugin:hello"]\ngranted = ["terminal-input", "terminal-output"]\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!; window; sleep 1
palette() { key ctrl+shift+p; xdotool type --delay 20 "$1"; sleep 0.5; key Return; sleep 1; }
palette 'Hello: type a greeting'
xdotool type --delay 20 ' > /tmp/plugin.txt'; key Return; sleep 1
check plugin_types_into_terminal "$(cat /tmp/plugin.txt 2>/dev/null)" "hello from a plugin"
palette 'Hello: run forever'
[ -d /out ] && import -window root /out/wasm-stopped.png
key Escape; sleep 0.5
xdotool type --delay 20 'echo alive > /tmp/alive.txt'; key Return; sleep 1
check app_survives_a_runaway_plugin "$(cat /tmp/alive.txt 2>/dev/null)" alive
kill -0 "$APP"; check app_still_running "$?" 0
kill "$APP" 2>/dev/null; sleep 0.5
# The output hook needs shell integration, to know where a command's output ends.
unset DUSKTERM_NO_SHELL_INTEGRATION
DUSKTERM_LOG=info duskterm >$T/app2.log 2>&1 & APP=$!; window; sleep 1.5
xdotool type --delay 20 'echo an error happened'; key Return; sleep 1.5
check output_hook_gets_finished_commands "$(grep -c 'output hook' $T/app2.log)" 1
[ -d /out ] && import -window root /out/wasm-output-hook.png
kill "$APP" 2>/dev/null
[ "$FAILED" -ne 0 ] && tail -5 $T/app.log
exit "$FAILED"
