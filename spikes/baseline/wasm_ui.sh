#!/bin/bash
# WASM plugins with real X11 input: an enabled plugin adds palette commands that type into
# the terminal; one that runs forever is stopped and the app keeps working. Then the installer:
# the fixture repository served by `git http-backend` (git mounted from the host, see
# run_flows.sh), installed from the Plugins page with one permission granted, updated to the
# next tag with the new permission granted, and uninstalled with its data.
#
# The smoke image has no git: the installer part needs the host's git (Arch, same libraries)
# mounted read-only. Run it with these extra `docker run` arguments, as run_flows.sh does:
#   -v /usr/bin/git:/usr/bin/git:ro -v /usr/lib/git-core:/usr/lib/git-core:ro
#   -v "$(readlink -f /usr/lib/libz-ng.so.2)":/usr/lib/libz-ng.so.2:ro
# Without git the installer checks fail with `git: command not found` in the output.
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
xdotool type --delay 20 'echo an error happened'; key Return
# The hook runs when the shell reports the command done, which can take a while under load.
for _ in $(seq 1 150); do grep -q 'output hook' $T/app2.log && break; sleep 0.2; done
check output_hook_gets_finished_commands "$(grep -c 'output hook' $T/app2.log)" 1
[ -d /out ] && import -window root /out/wasm-output-hook.png
kill "$APP" 2>/dev/null; sleep 0.5

# The installer, in a fresh configuration.
export DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_CONFIG_DIR=$T/dt-inst DUSKTERM_TEST_PLUGINS_DUMP=$T/plugins.txt
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
mkdir -p "$DUSKTERM_CONFIG_DIR"; printf 'version = 1\n' > "$CONFIG"
sh /fixtures/make_plugin_repos.sh $T/fx /fixtures/hello.wasm >/dev/null
python3 /scripts/git_http.py $T/fx/repos 8765 & SERVER=$!
# Waits up to 30 s for a line of the installer's dump.
dumped() { for _ in $(seq 1 150); do grep -q "$1" $T/plugins.txt 2>/dev/null && return 0; sleep 0.2; done; return 1; }
duskterm >$T/app3.log 2>&1 & APP=$!; window; sleep 1
palette 'Plugins: Install from repository'
xdotool type --delay 20 'http://127.0.0.1:8765/hello.git'; key Tab
xdotool type --delay 20 '0.1.0'; key Return
dumped 'confirm install hello 0.1.0'; check install_card_shown "$?" 0
sleep 1; [ -d /out ] && import -window root /out/plugin-install-card.png
# Up to the only checkbox (terminal-output), tick it, then Install.
key Up; key space
[ -d /out ] && import -window root /out/plugin-install-card-ticked.png
key Return
dumped 'notice Hello 0.1.0 is installed'; check installed "$?" 0
check granted_only_ticked "$(grep -c 'granted = \["terminal-output"\]' "$CONFIG")" 1
[ -d /out ] && import -window root /out/plugin-installed.png
# Escape leaves the URL field, the second one closes the settings.
key Escape; key Escape; sleep 0.5
# Not granted: the command runs and is refused.
palette 'Hello: type a greeting'
dumped 'not allowed to type'; check command_refused_without_grant "$?" 0
key Escape; sleep 0.5
palette 'Plugins: Update Hello'
dumped 'confirm update hello 0.1.0 0.2.0 added terminal-input'; check update_card_shows_new_permission "$?" 0
sleep 1; [ -d /out ] && import -window root /out/plugin-update-card.png
key Up; key space; key Return
dumped 'notice Hello is updated to 0.2.0'; check updated "$?" 0
check update_keeps_and_adds_grants "$(grep -c 'granted = \["terminal-output", "terminal-input"\]' "$CONFIG")" 1
palette 'Hello: type a greeting'
xdotool type --delay 20 ' > /tmp/plugin2.txt'; key Return; sleep 1
check updated_plugin_types "$(cat /tmp/plugin2.txt 2>/dev/null)" "hello from a plugin"
mkdir -p "$DUSKTERM_CONFIG_DIR/plugin-data/hello"; echo kept > "$DUSKTERM_CONFIG_DIR/plugin-data/hello/notes.txt"
palette 'Plugins: Uninstall Hello'
dumped 'confirm uninstall hello'; check uninstall_asks "$?" 0
key Left; key Return
dumped 'confirm data hello'; check data_asked_separately "$?" 0
[ -d /out ] && import -window root /out/plugin-data-card.png
key Left; key Return
dumped 'notice Hello is uninstalled'; check uninstalled "$?" 0
check plugins_dir_empty "$(ls -A "$DUSKTERM_CONFIG_DIR/plugins" | wc -l)" 0
check data_removed "$(ls "$DUSKTERM_CONFIG_DIR/plugin-data" | wc -l)" 0
check config_forgotten "$(grep -c 'plugin:hello' "$CONFIG")" 0
kill "$APP" "$SERVER" 2>/dev/null
[ "$FAILED" -ne 0 ] && { tail -5 $T/app.log; tail -20 $T/app3.log; cat $T/plugins.txt; }
exit "$FAILED"
