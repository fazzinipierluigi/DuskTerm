#!/bin/bash
# System stats bar with real X11 input: local values on the left, the SSH server's through one
# exec channel, closed on focus change, hide and disable; idle CPU of the app. Then the bar
# editor: drag, click, color and reorder, the preview matching the bar pixel for pixel. Needs the test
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
# Task 18's config (no style, color or label) loads unchanged.
grep -q '^items=cpu:number:auto,ram:number:auto,disk:number:auto,net:number:auto$' $T/stats.txt; check old_config_items "$?" 0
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
# Moving the bar keeps its samples: no new channel.
check side_change_keeps_channel "$(ex)" 15
sleep 1; [ -d /out ] && import -window root /out/stats_top.png

# --- Disabled: the channel closes and the bar leaves ---
config false top
wait_stats '^off'
wait_log '^stats-closed' 15
check disable_closes_channel "$(cl)" 15
check no_open_channels "$(( $(ex) - $(cl) ))" 0
sleep 1; check no_script_left_after_disable "$(scripts)" 0
echo "idle_cpu_module_off_percent: $(cpu)"

# --- A dropped connection: "Not available", and no new channel until the focus moves ---
config true top
wait_log '^stats-exec' 16
wait_stats '^state=values'
kill "$SRV"; wait "$SRV" 2>/dev/null
wait_stats '^state=not-available'
check dropped_connection_not_available "$(field state)" not-available
test_server 2240 $T/ssh.log $T/hostkey & SRV=$!; sleep 8
check no_retry_storm "$(ex)" 16
kill -0 "$APP" 2>/dev/null; check app_still_running "$?" 0

kill "$APP" "$SRV" 2>/dev/null; wait "$APP" 2>/dev/null

# --- The bar editor: drag, click, color, reorder; the preview is the bar ---
export DT_PROBE_WINDOW=1150x880 DUSKTERM_TEST_STATS_LAYOUT=$T/layout.txt DUSKTERM_TEST_STATS_EDITOR=$T/editor.txt DUSKTERM_TEST_DUMP=$T/dump.txt
printf 'version = 1\n[terminal]\ncursor_blink = false\n[modules]\nstats = true\n[module_settings.stats]\nside = "bottom"\ninterval_s = 1\n' > "$CONFIG"
rm -f $T/layout.txt $T/editor.txt $T/stats.txt
duskterm >$T/app2.log 2>&1 & APP=$!; window
wait_stats '^state=values'
box() { for _ in $(seq 1 50); do l=$(grep "^$1 " $T/layout.txt 2>/dev/null); [ -n "$l" ] && break; sleep 0.2; done; echo "$l"; }
center() { box "$1" | awk '{printf "%d %d", $2+$4/2, $3+$5/2}'; }
click() { read -r x y <<<"$(center "$1")"; xdotool mousemove --window "$W" "$x" "$y" click 1; sleep 0.6; }
drag() {
  read -r x y <<<"$(center "$1")"; read -r tx ty <<<"$(center "$2")"
  xdotool mousemove --window "$W" "$x" "$y" mousedown 1; sleep 0.2
  for i in 1 2 3 4 5 6 7 8; do xdotool mousemove --window "$W" $((x + (tx - x) * i / 8)) $((y + (ty - y) * i / 8)); sleep 0.05; done
  sleep 0.2; xdotool mouseup 1; sleep 0.8
}
efield() { for _ in 1 2 3 4 5; do v=$(sed -n "s/^$1=//p" $T/editor.txt 2>/dev/null); [ -n "$v" ] && break; sleep 0.2; done; echo "$v"; }
metrics() { grep -o 'metric = "[a-z0-9_]*"' "$CONFIG" | sed 's/metric = "\(.*\)"/\1/' | paste -sd,; }
saved() { for _ in $(seq 1 25); do grep -q "$1" "$CONFIG" && return 0; sleep 0.2; done; return 1; }
key ctrl+comma; sleep 0.3
for _ in $(seq 1 30); do [ "$(sed -n 's/^selected=//p' $T/dump.txt)" = "System stats" ] && break; key Tab; done
check reached_stats_page "$(sed -n 's/^selected=//p' $T/dump.txt)" "System stats"
box 'palette:load1' >/dev/null
drag 'palette:load1' 'preview:1'
check drag_load_into_bar "$(metrics)" "cpu,load1,ram,disk,net"
click 'preview:0'
check click_selects_cpu "$(efield selected)" 0
click 'edit:style:sparkline'
saved 'style = "sparkline"'; check cpu_style_sparkline_saved "$?" 0
click 'edit:color'
check color_picker_open "$(efield picker)" true
xdotool type --delay 30 '#e5534b'; key Return
saved 'color = "#e5534b"'; check cpu_color_saved "$?" 0
# Keyboard: the editor has it after the click; Right moves CPU after Load.
key Right
check keyboard_reorders "$(metrics)" "load1,cpu,ram,disk,net"
# Drag to reorder: Network to the front.
drag 'preview:4' 'preview:0'
check drag_reorders "$(metrics)" "net,load1,cpu,ram,disk"
# Tab three times to RAM, Enter to edit, Right twice: Graph then Gauge.
key Tab; key Tab; key Tab; key Return; key Right; key Right; key Escape
check keyboard_style_gauge "$(efield items | cut -d, -f4)" "ram:gauge"
# Three more from the palette: eight items in all.
click 'palette:uptime'; click 'palette:processes'; click 'palette:temperature'
check eight_items "$(metrics | tr ',' '\n' | wc -l)" 8
key Escape
check keyboard_left_editor "$(efield cursor)" none
sleep 3
[ -d /out ] && import -window root /out/stats_editor.png
# Every item, in the preview and in the bar, pixel for pixel. The preview scrolls when the bar
# is wider than it: items out of its view are compared after scrolling right.
inside() { read -r _ vx vy vw vh <<<"$(box 'preview:view')"; read -r _ x y w h <<<"$(box "preview:$1")"
  awk -v x="$x" -v w="$w" -v vx="$vx" -v vw="$vw" 'BEGIN{exit !(x >= vx && x + w <= vx + vw)}'; }
same() {
  for _ in 1 2 3; do
    import -window "$W" $T/px.png
    a=$(box "bar:$1" | awk '{printf "%dx%d+%d+%d", $4, $5, $2+0.5, $3+0.5}')
    b=$(box "preview:$1" | awk '{printf "%dx%d+%d+%d", $4, $5, $2+0.5, $3+0.5}')
    magick $T/px.png -crop "$a" +repage $T/a.png; magick $T/px.png -crop "$b" +repage $T/b.png
    # IMv7 prints "<count> (<fraction>)": the count is what matters.
    # A 25% fuzz absorbs glyph antialiasing that differs by up to a fifth of a shade on a few
    # edge pixels of the same text (seen on the item after a text of fractional width); a
    # different digit, color or graph differs by far more.
    d=$(compare -metric AE -fuzz 25% $T/a.png $T/b.png null: 2>&1 | awk '{print $1}')
    # Less than one whole pixel of difference in all, after the fuzz.
    [ "${a%%+*}" = "${b%%+*}" ] && awk -v d="$d" 'BEGIN{exit !(d < 1)}' && { echo 0; return; }
    sleep 0.4
  done
  [ -d /out ] && { cp $T/a.png /out/diff_bar_$1.png; cp $T/b.png /out/diff_preview_$1.png; }
  echo "size ${a%%+*} vs ${b%%+*}, $d px"
}
grep -q '^preview:[0-9]* [0-9]* [0-9]* ' $T/layout.txt && ! grep -E '^preview:(bar|view|[0-9]+) ' $T/layout.txt | awk '{print $2, $3}' | grep -q '\.'
check preview_on_whole_pixels "$?" 0
DONE=""
for pass in 1 2 3; do
  for i in 0 1 2 3 4 5 6 7; do
    case " $DONE " in *" $i "*) continue ;; esac
    inside "$i" || continue
    r=$(same "$i"); check "preview_matches_bar_item_$i" "$r" 0; DONE="$DONE $i"
  done
  # Scroll the preview to its right end for the items that were out of view.
  # Over the bar, in the middle of the preview.
  read -r x _ <<<"$(center 'preview:view')"; read -r _ y <<<"$(center 'preview:bar')"; xdotool mousemove --window "$W" $((x - 5)) "$y"; sleep 0.2
  xdotool mousemove --window "$W" "$x" "$y"; sleep 0.3
  before=$(box 'preview:bar' | awk '{print $2}')
  for _ in $(seq 1 15); do xdotool click 7; sleep 0.05; done
  for _ in $(seq 1 25); do [ "$(box 'preview:bar' | awk '{print $2}')" != "$before" ] && break; sleep 0.2; done; sleep 0.5
done
check every_item_compared "$(echo $DONE | wc -w)" 8
grep -q '^items=net:number:auto,load1:number:auto,cpu:sparkline:#e5534b,ram:gauge:auto,disk:number:auto,uptime:number:auto,processes:number:auto,temperature:number:auto$' $T/stats.txt; check bar_has_new_list "$?" 0
# Leave the settings: the bar with eight items over a terminal, idle.
key Escape; sleep 1
[ -d /out ] && import -window root /out/stats_bar_graphs.png
echo "idle_cpu_eight_items_1s_percent: $(cpu)"
# At the default interval, 2 s.
sed -i 's/^interval_s = 1/interval_s = 2/' "$CONFIG"; sleep 3
echo "idle_cpu_eight_items_percent: $(cpu)"
sed -i 's/^side = "bottom"/side = "left"/' "$CONFIG"
wait_stats '^side=left'; sleep 3
[ -d /out ] && import -window root /out/stats_bar_left_graphs.png
kill -0 "$APP" 2>/dev/null; check editor_app_still_running "$?" 0

kill "$APP" "$SRV" 2>/dev/null
[ "$FAILED" -ne 0 ] && { tail -5 $T/app.log; tail -5 $T/app2.log; cat $T/ssh.log | grep -v '^data' | tail; cat $T/stats.txt $T/editor.txt $T/layout.txt; sed -n '/module_settings/,$p' "$CONFIG"; }
exit "$FAILED"
