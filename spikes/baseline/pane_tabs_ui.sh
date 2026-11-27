#!/bin/bash
# Dragging a pane by its header bar out of its tab, with real X11 mouse drags: dropped on the
# tab bar's empty space it becomes a tab of its own, dropped on another tab it joins that tab
# (right of its focused pane) and a tab left empty closes, dropped outside the window it opens in
# a new window with its terminal and scrollback. The session file keeps the second window and a
# restart opens it again; closing its last tab closes only that window. Then tmux control mode:
# the tab bar is `break-pane`, another tab of the session is `join-pane`, and a move into a
# local tab or out of the window is refused with a notice.
# Panes, bars, tabs and drop highlights are found through DUSKTERM_TEST_LAYOUT (name x y width
# height padding). Screenshots go to /out.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=900x560 DUSKTERM_CONFIG_DIR=$T/dt-tabs DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_LAYOUT=$T/layout.txt DUSKTERM_TEST_SCREEN=$T/screen.txt DUSKTERM_TEST_TMUX=$T/cc.txt
export DUSKTERM_TEST_TABS=$T/tabs.txt DUSKTERM_TEST_NOTICES=$T/notices.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > $T/o.xml; openbox --config-file $T/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
SESSION=$DUSKTERM_CONFIG_DIR/session.toml
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.8; }
run() { xdotool type --delay 15 "$1"; xdotool key Return; sleep 0.5; }
windows() { xdotool search --onlyvisible --class duskterm 2>/dev/null; }
# Every pane shows its bar, so a tab's only pane can be dragged too.
config() { printf 'version = 1\n[terminal]\ncursor_blink = false\npane_header = "always"\n[modules]\ntmux = true\n' > $DUSKTERM_CONFIG_DIR/config.toml; }
launch() {
  rm -f $T/layout.txt
  duskterm >>$T/app.log 2>&1 & APP=$!
  for _ in $(seq 1 100); do W=$(windows | head -1); [ -n "$W" ] && break; sleep 0.1; done
  xdotool windowfocus "$W"; sleep 1.5
}
stop() { kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null; }
# Bounds "x y w h" (integers) of probe $1#$2, read again while a frame is being written.
box() {
  local line
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    line=$(grep "^$1#$2 " $T/layout.txt 2>/dev/null | head -1)
    [ "$(echo "$line" | wc -w)" -ge 5 ] && break; sleep 0.1
  done
  echo "$line" | awk '{printf "%d %d %d %d", $2, $3, $4, $5}'
}
count() { grep -c "^$1#" $T/layout.txt 2>/dev/null; }
# The center "x y" of probe $1#$2.
center() { box "$1" "$2" | awk '{printf "%d %d", $1 + $3 / 2, $2 + $4 / 2}'; }
# Presses the title of bar $1 and moves to point "$2 $3" (window coordinates) in small steps.
hold() {
  local from; from=$(box pane-bar-title "$1")
  set -- $from $2 $3
  local x=$(($1 + 30)) y=$(($2 + $4 / 2)) tx=$5 ty=$6
  xdotool mousemove --window "$W" $x $y; sleep 0.2
  xdotool mousedown 1; sleep 0.2
  for i in 1 2 3 4 5 6 7 8; do
    xdotool mousemove --window "$W" $((x + (tx - x) * i / 8)) $((y + (ty - y) * i / 8)); sleep 0.08
  done
  sleep 0.6
}
release() { xdotool mouseup 1; sleep 1; }
shot() { [ -d /out ] && import -window "${2:-$W}" /out/$1.png; }
# The focused pane's text still holds `$1` once something new is printed in it.
holds() { run "echo probe-$RANDOM"; grep -c "$1" $T/screen.txt 2>/dev/null | awk '{print ($1 > 0) ? "yes" : "no"}'; }
# The tab bar's empty space, right of the "+" and profiles buttons.
EMPTY="650 19"

config; rm -f $SESSION
launch
run 'echo MARK-A-$((6*7))'
key ctrl+shift+s
run 'echo MARK-B-$((6*7))'
check one_tab_two_panes "$(cat $T/tabs.txt) $(count pane)" "1 2"
shot 1-start

# 1. The right pane dropped on the tab bar's empty space: a tab of its own, shown.
hold 1 $EMPTY
check bar_highlighted "$(count tab-bar-drop)" 1
check no_pane_zone_over_the_bar "$(count pane-drop-zone)" 0
shot 2-drag-over-tab-bar
release
check bar_drop_makes_a_tab "$(cat $T/tabs.txt)" 2
check new_tab_has_the_pane "$(count pane)" 1
check bar_highlight_gone "$(count tab-bar-drop)" 0
check own_tab_keeps_scrollback "$(holds MARK-B-42)" yes
shot 3-own-tab

# 2. A tab's only pane dropped on the bar stays where it is.
hold 0 $EMPTY
check lone_pane_bar_is_no_target "$(count tab-bar-drop)" 0
release
check lone_pane_stays "$(cat $T/tabs.txt) $(count pane)" "2 1"

# 3. That pane dropped on the first tab: it joins it on the right and its own tab closes.
hold 0 $(center tab 0)
check tab_highlighted "$(count tab-drop)" 1
shot 4-drag-over-tab
release
check emptied_tab_closes "$(cat $T/tabs.txt)" 1
check tab_drop_joins "$(count pane)" 2
check joined_on_the_right "$(( $(box pane-bar-focused 0 | cut -d' ' -f1) > $(box pane 0 | cut -d' ' -f1) + 20 ))" 1
check joined_pane_keeps_scrollback "$(holds MARK-B-42)" yes
shot 5-joined

# 4. Dropped outside the window: a second window opens with the pane, still running.
read WX WY WW WH <<< "$(xdotool getwindowgeometry --shell "$W" | grep -E '^(X|Y|WIDTH|HEIGHT)=' | cut -d= -f2 | paste -sd' ')"
hold 1 $((WW + 90)) 200
check no_highlight_outside "$(count pane-drop-zone)$(count tab-bar-drop)$(count tab-drop)" 000
release
sleep 1
check second_window_opened "$(windows | wc -l)" 2
W2=$(windows | grep -v "^$W$" | head -1)
check first_window_keeps_one_pane "$(cat $T/tabs.txt)" 1
# Where the pane was dropped (the pointer stops at the screen's edge), inside the new window once
# it is fitted to the screen.
read X2 Y2 W2W W2H <<< "$(xdotool getwindowgeometry --shell "$W2" | grep -E '^(X|Y|WIDTH|HEIGHT)=' | cut -d= -f2 | paste -sd' ')"
DROPX=$(( WX + WW + 90 > 1199 ? 1199 : WX + WW + 90 ))
check new_window_where_dropped "$(( X2 <= DROPX && X2 + W2W >= DROPX - 40 ))" 1
xdotool windowfocus "$W2"; sleep 0.6
check moved_pane_keeps_scrollback "$(holds MARK-B-42)" yes
shot 6-new-window "$W2"
shot 7-first-window "$W"
check app_running "$(kill -0 $APP 2>/dev/null && echo yes)" yes

# 5. The session keeps the second window; a restart opens both again.
sleep 1.5
check session_keeps_the_window "$(grep -c '^\[\[windows\]\]' $SESSION)" 1
check session_window_has_its_tab "$(grep -c '^\[\[windows.tabs\]\]' $SESSION)" 1
cp $SESSION /out/session.toml 2>/dev/null
stop
launch
sleep 1.5
check restart_opens_both_windows "$(windows | wc -l)" 2
W2=$(windows | grep -v "^$W$" | head -1)
shot 8-restored-second "$W2"

# 6. The second window's last tab closes that window only.
xdotool windowfocus "$W2"; sleep 0.5
key ctrl+shift+w
sleep 1
check last_tab_closes_its_window "$(windows | wc -l)" 1
check app_still_running "$(kill -0 $APP 2>/dev/null && echo yes)" yes
sleep 1.5
check session_drops_the_window "$(grep -c '^\[\[windows\]\]' $SESSION)" 0
stop

# 7. tmux control mode: window one (two panes) and window two (one pane), after a local tab.
mkdir -p $T/local-tmux
L="env TMUX_TMPDIR=$T/local-tmux tmux"
$L new -d -s ctl -x 120 -y 40 -n one; $L split-window -h -t ctl:one; $L new-window -d -t ctl -n two
export TMUX_TMPDIR=$T/local-tmux
rm -f $SESSION
launch
key ctrl+shift+p; xdotool type --delay 20 'tmux: Attach in control mode'; sleep 0.4; key Return; sleep 0.8
xdotool type --delay 20 'ctl'; sleep 0.3; key Return
for _ in $(seq 1 100); do grep -q '^two:1' $T/cc.txt 2>/dev/null && break; sleep 0.2; done
check cc_windows "$(paste -sd, $T/cc.txt)" "one:2,two:1"
sleep 1
# The local tab is tab 0, the control tabs follow in tmux's order.
xdotool mousemove --window "$W" $(center tab 1) click 1; sleep 1
check cc_one_shown "$(count pane)" 2
hold 1 $EMPTY
release
for _ in $(seq 1 50); do [ "$($L list-windows -t ctl | wc -l)" = 3 ] && break; sleep 0.2; done
check cc_bar_is_break_pane "$($L list-windows -t ctl | wc -l) $($L list-panes -t ctl:one | wc -l)" "3 1"
sleep 1
check cc_new_window_is_a_tab "$(wc -l < $T/cc.txt)" 3
shot 9-tmux-broken-out
# The broken-out pane (now shown, tmux selected its window) joins window two.
TWO=$(grep -n '^two:' $T/cc.txt | cut -d: -f1)
check cc_broken_out_shown "$(count pane)" 1
hold 0 $(center tab "$TWO")
release
for _ in $(seq 1 50); do [ "$($L list-windows -t ctl | wc -l)" = 2 ] && break; sleep 0.2; done
check cc_tab_is_join_pane "$($L list-windows -t ctl | wc -l) $($L list-panes -t ctl:two | wc -l)" "2 2"
sleep 1
shot 10-tmux-joined
# Into the local tab, or out of the window: refused, tmux unchanged.
xdotool mousemove --window "$W" $(center tab "$TWO") click 1; sleep 1
hold 0 $(center tab 0)
release
check cc_local_tab_refused "$(grep -c '^notice Pane not moved|A tmux pane' $T/notices.txt)" 1
read WX WY WW WH <<< "$(xdotool getwindowgeometry --shell "$W" | grep -E '^(X|Y|WIDTH|HEIGHT)=' | cut -d= -f2 | paste -sd' ')"
hold 0 $((WW + 90)) 200
release
check cc_new_window_refused "$(grep -c '^notice Pane not moved|A tmux pane' $T/notices.txt)" 2
check cc_still_one_window "$(windows | wc -l)" 1
shot 11-tmux-refused
check cc_tmux_unchanged "$($L list-windows -t ctl | wc -l) $($L list-panes -t ctl:two | wc -l)" "2 2"
# A local pane into a control tab: refused too.
xdotool mousemove --window "$W" $(center tab 0) click 1; sleep 1
hold 0 $(center tab "$TWO")
release
check cc_local_pane_refused "$(grep -c '^notice Pane not moved|Only a pane' $T/notices.txt)" 1
check cc_tmux_still_unchanged "$($L list-panes -t ctl:two | wc -l)" 2
stop
$L kill-server 2>/dev/null
check no_panics "$(grep -c panicked $T/app.log)" 0
exit $FAILED
