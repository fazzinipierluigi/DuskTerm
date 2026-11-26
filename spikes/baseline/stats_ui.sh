#!/bin/bash
# System stats bar with real X11 input: local values on the left, the SSH server's through one
# exec channel, closed on focus change, hide and disable; idle CPU of the app. Needs the test
# server. Waits poll the dump and the server log, so a busy machine slows the flow down.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x700 DUSKTERM_CONFIG_DIR=$T/dt-stats DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_STATS=$T/stats.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.6; }
# Waits up to 20 s for the dump to hold `pattern`, or the log to hold `count` lines of it.
wait_stats() { for _ in $(seq 1 100); do grep -q "$1" $T/stats.txt 2>/dev/null && return; sleep 0.2; done; }
wait_log() { for _ in $(seq 1 100); do [ "$(grep -c "$1" $T/ssh.log 2>/dev/null)" -ge "$2" ] && return; sleep 0.2; done; }
field() { for _ in 1 2 3 4 5; do v=$(sed -n "s/^$1=//p" $T/stats.txt); [ -n "$v" ] && break; sleep 0.2; done; echo "$v"; }
# The app's CPU use over 10 s, in percent of one core, from /proc (utime + stime). The cursor
# does not blink, so the bar's own repaints are what is left.
cpu() { a=$(awk '{print $14+$15}' /proc/$APP/stat); sleep 10; b=$(awk '{print $14+$15}' /proc/$APP/stat); awk -v d=$((b-a)) -v hz=$(getconf CLK_TCK) 'BEGIN{printf "%.2f", d*100/hz/10}'; }
scripts() { ps -eo args | grep -c '[d]t-stats'; }
palette() { key ctrl+shift+p; xdotool type --delay 20 "$1"; sleep 0.4; key Return; sleep 0.6; }
config() {
  printf 'version = 1\n[ssh]\nverify_host_keys = false\n[terminal]\ncursor_blink = false\n[modules]\nstats = %s\n[module_settings.stats]\nside = "%s"\ninterval_s = 2\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2240\nuser = "dusk"\n' "$1" "$2" > "$CONFIG"
}
config true left
test_server 2240 $T/ssh.log $T/hostkey & SRV=$!; sleep 0.5
duskterm >$T/app.log 2>&1 & APP=$!; window

# --- Local values on the left ---
wait_stats '^state=values'
check bar_on_the_left "$(field side)" left
check local_source "$(field source)" local
check local_values "$(field state)" values
grep -q '^text=CPU [0-9]*% · RAM [0-9]*% · Disk [0-9]*% · ↓ .*B/s ↑ .*B/s$' $T/stats.txt; check local_text_has_every_item "$?" 0
sleep 1; [ -d /out ] && import -window root /out/stats_left.png
echo "idle_cpu_bar_shown_percent: $(cpu)"

# --- An SSH tab: the server's values through one exec channel ---
key ctrl+shift+e; xdotool type --delay 15 'lab'; sleep 0.3; key Return; sleep 1
xdotool type --delay 15 'pw'; sleep 0.2; key Return
wait_log '^stats-exec' 1
wait_stats '^source=remote'
wait_stats '^state=values'
check remote_source "$(field source)" "remote dusk@127.0.0.1:2240"
check remote_values "$(field state)" values
check one_exec_channel "$(grep -c '^stats-exec' $T/ssh.log)" 1
sleep 1; [ -d /out ] && import -window root /out/stats_remote_left.png

# --- Focus change closes the channel; focusing the SSH tab again opens a new one ---
ex() { grep -c '^stats-exec' $T/ssh.log; }
cl() { grep -c '^stats-closed' $T/ssh.log; }
key alt+1
wait_log '^stats-closed' 1
check focus_change_closes_channel "$(cl)" 1
wait_stats '^source=local'
wait_stats '^state=values'
check back_to_local "$(field source)" local
# Another local tab is the same machine: its samples go on, nothing restarts.
key ctrl+shift+t; sleep 0.4
check second_local_tab_keeps_values "$(field state)" values
key alt+1; sleep 0.4
check first_local_tab_keeps_values "$(field state)" values
key alt+2
wait_log '^stats-exec' 2
check refocus_opens_one_channel "$(ex)" 2
# Repeated focus switches close every channel they open (OpenSSH allows 10 per connection).
for i in 1 2 3 4 5 6 7 8 9 10 11 12; do key alt+1; wait_log '^stats-closed' $((i + 1)); key alt+2; wait_log '^stats-exec' $((i + 2)); done
check switches_open_one_channel_each "$(ex)" 14
check switches_close_every_channel "$(cl)" 13
wait_stats '^state=values'
check stats_after_many_switches "$(field state)" values

# --- Hide: saved, the channel closes, nothing samples, idle CPU ~0 ---
palette 'System stats: Show or hide'
wait_log '^stats-closed' 14
check hide_closes_channel "$(cl)" 14
check hidden "$(field hidden)" true
grep -q '^visible = false' "$CONFIG"; check hide_is_saved "$?" 0
sleep 1; check no_script_left_on_server "$(scripts)" 0
echo "idle_cpu_bar_hidden_percent: $(cpu)"
check no_channel_while_hidden "$(ex)" 14

# --- Shown again on top, beside the tab bar ---
palette 'System stats: Show or hide'
wait_log '^stats-exec' 15
grep -q '^visible = true' "$CONFIG"; check show_is_saved "$?" 0
config true top
wait_stats '^side=top'
wait_stats '^state=values'
check bar_on_top "$(field side)" top
sleep 1; [ -d /out ] && import -window root /out/stats_top.png

# --- Disabled: the channel closes and the bar leaves ---
config false top
wait_stats '^off'
wait_log '^stats-closed' 16
check disable_closes_channel "$(cl)" 16
check no_open_channels "$(( $(ex) - $(cl) ))" 0
sleep 1; check no_script_left_after_disable "$(scripts)" 0
echo "idle_cpu_module_off_percent: $(cpu)"

# --- A dropped connection: "Not available", and no new channel until the focus moves ---
config true top
wait_log '^stats-exec' 17
wait_stats '^state=values'
kill "$SRV"; wait "$SRV" 2>/dev/null
wait_stats '^state=not-available'
check dropped_connection_not_available "$(field state)" not-available
test_server 2240 $T/ssh.log $T/hostkey & SRV=$!; sleep 8
check no_retry_storm "$(ex)" 17
kill -0 "$APP" 2>/dev/null; check app_still_running "$?" 0

kill "$APP" "$SRV" 2>/dev/null
[ "$FAILED" -ne 0 ] && { tail -5 $T/app.log; cat $T/ssh.log | grep -v '^data' | tail; cat $T/stats.txt; }
exit "$FAILED"
