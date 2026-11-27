#!/bin/bash
# The pane header bar with real X11 input: hidden with one pane, shown on every pane of a split
# (setting "Only when split"), Always and Never respected; its buttons split right and down next
# to their own pane, maximize and restore the exact layout, and close only their pane. The bars
# and their buttons are found through DUSKTERM_TEST_LAYOUT (name x y width height padding).
# Screenshots go to /out.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=900x560 DUSKTERM_CONFIG_DIR=$T/dt-bar DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_LAYOUT=$T/layout.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > $T/o.xml; openbox --config-file $T/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.8; }
run() { xdotool type --delay 15 "$1"; xdotool key Return; sleep 0.5; }
# No cursor blink: frames come only from changes, so the layout file holds still between them
# (each pane's cursor blinks on its own, and a frame being written reads as an empty file).
start() {
  printf 'version = 1\n%s\n[terminal]\ncursor_blink = false\n' "$1" | awk '/^\[terminal\]$/ { if (seen++) next } { print }' > $DUSKTERM_CONFIG_DIR/config.toml
  rm -f $DUSKTERM_CONFIG_DIR/session.json $T/layout.txt
  duskterm >$T/app.log 2>&1 & APP=$!
  for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
  xdotool windowfocus "$W"; sleep 1.5
}
stop() { kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null; }
# Number of bars drawn in the last frame.
bars() { cat $T/layout.txt 2>/dev/null | grep -c "^pane-bar-title#"; }
# Bounds of every bar title, in layout order: the panes' places and sizes.
places() { grep '^pane-bar-title#' $T/layout.txt | cut -d' ' -f2-5 | tr '\n' ';'; }
# Clicks the center of button $1 (pane-bar-close, ...) of the pane at layout index $2.
press() {
  local line; line=$(grep "^$1#$2 " $T/layout.txt)
  [ -n "$line" ] || { echo "press $1#$2: FAIL (no such button)"; FAILED=1; return; }
  set -- $line
  local x=${2%.*} y=${3%.*} w=${4%.*} h=${5%.*}
  xdotool mousemove --window "$W" $((x + w / 2)) $((y + h / 2)) click 1; sleep 0.8
  xdotool mousemove --window "$W" 5 400; sleep 0.4
}
# Buttons $1 drawn on their bar's line, not wrapped to the hidden second line.
on_bar() {
  awk -v b="$1" '$1 ~ /^pane-bar-title#/ { split($1, k, "#"); t[k[2]] = $3 }
    $1 ~ "^" b "#" { split($1, k, "#"); y[k[2]] = $3 }
    END { n = 0; for (i in y) { d = y[i] - t[i]; if (d < 6 && d > -6) n++ } print n }' $T/layout.txt
}
shot() { [ -d /out ] && import -window "$W" /out/$1.png; }

# 1. Default setting: no bar with one pane, a bar on each pane of a split.
start ''
run 'printf "\033]0;left pane\007"; clear'
check one_pane_has_no_bar "$(bars)" 0
key ctrl+shift+s
run 'printf "\033]0;right pane with a long title that cannot fit\007"; clear'
check split_shows_two_bars "$(bars)" 2
shot 1-split
# Split down from the left pane's bar while the right pane is focused: the new pane goes under
# the left one, so the right pane keeps the full height.
press pane-bar-split-down 0
check split_down_adds_a_pane "$(bars)" 3
# Layout order is now left, under the left, right: the new bar sits low on the left, the right
# pane's bar stays at the top.
under=$(places | cut -d';' -f2); right=$(places | cut -d';' -f3)
check new_pane_is_under_the_left "$(echo $under | awk '{print ($1 < 100 && $2 > 200) ? "yes" : "no"}')" yes
check right_pane_keeps_the_top "$(echo $right | awk '{print ($1 > 300 && $2 < 100) ? "yes" : "no"}')" yes
run 'printf "\033]0;under the left\007"; clear'
shot 2-split-down
press pane-bar-split-right 2
check split_right_adds_a_pane "$(bars)" 4
shot 3-split-right
BEFORE=$(places)
# Maximize the first pane, then restore: the layout comes back exactly.
press pane-bar-maximize 0
check maximize_shows_one_pane "$(bars)" 1
shot 4-maximized
press pane-bar-maximize 0
check restore_shows_every_pane "$(bars)" 4
check restore_keeps_every_size "$(places)" "$BEFORE"
shot 5-restored
# Close the second pane only.
press pane-bar-close 1
check close_closes_one_pane "$(bars)" 3
check app_still_running "$(kill -0 $APP 2>/dev/null && echo yes)" yes
shot 6-closed
# The smallest window: the bars fit, the titles end in an ellipsis.
xdotool windowsize "$W" 400 300; sleep 1.2
check small_window_keeps_bars "$(bars)" 3
check small_window_keeps_every_close "$(on_bar pane-bar-close)" 3
check narrow_panes_drop_split_right "$( [ "$(on_bar pane-bar-split-right)" -lt 3 ] && echo yes)" yes
shot 7-small
xdotool windowsize "$W" 900 560; sleep 1
press pane-bar-close 0
press pane-bar-close 0
check last_bar_hides_with_one_pane "$(bars)" 0
stop

# 2. Always: a single pane has its bar.
start '[terminal]
pane_header = "always"
'
check always_shows_a_single_bar "$(bars)" 1
shot 8-always
stop

# 3. Never: no bar even on a split.
start '[terminal]
pane_header = "never"
'
key ctrl+shift+s
check never_shows_no_bar "$(bars)" 0
shot 9-never
stop
check no_panics "$(grep -c panicked $T/app.log)" 0
exit $FAILED
