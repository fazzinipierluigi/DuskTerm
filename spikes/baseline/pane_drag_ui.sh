#!/bin/bash
# Dragging a pane by its header bar with real X11 mouse drags: dropped near an edge of another
# pane it docks on that side (all four), at the center the two swap, Escape cancels and a drop on
# itself changes nothing. The moved pane keeps its terminal: its earlier output is still in its
# scrollback. Then a tmux control tab, where the drop is tmux's `move-pane` / `swap-pane`.
# Panes, bars and the drop-zone highlight are found through DUSKTERM_TEST_LAYOUT
# (name x y width height padding). Screenshots go to /out.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=900x560 DUSKTERM_CONFIG_DIR=$T/dt-drag DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_LAYOUT=$T/layout.txt DUSKTERM_TEST_SCREEN=$T/screen.txt DUSKTERM_TEST_TMUX=$T/cc.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > $T/o.xml; openbox --config-file $T/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.8; }
run() { xdotool type --delay 15 "$1"; xdotool key Return; sleep 0.5; }
start() {
  # No cursor blink: frames come only from changes, so the layout file holds still between them.
  printf 'version = 1\n[terminal]\ncursor_blink = false\npane_header = "%s"\n[modules]\ntmux = true\n' "${HEADER:-split}" > $DUSKTERM_CONFIG_DIR/config.toml
  rm -f $DUSKTERM_CONFIG_DIR/session.json $DUSKTERM_CONFIG_DIR/session.toml $T/layout.txt
  duskterm >>$T/app.log 2>&1 & APP=$!
  for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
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
# Every pane's bounds in layout order.
places() { grep '^pane#' $T/layout.txt | cut -d' ' -f2-5 | tr '\n' ';'; }
# Point "x y" inside pane $1 at shares $2, $3 of its width and height.
at() { box pane "$1" | awk -v fx="$2" -v fy="$3" '{printf "%d %d", $1 + $3 * fx, $2 + $4 * fy}'; }
# Presses the title of bar $1 and moves to point "$2 $3" in small steps, the button held.
hold() {
  set -- $1 $2 $3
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
release() { xdotool mouseup 1; sleep 0.8; xdotool mousemove --window "$W" 5 300; sleep 0.4; }
# Drags bar $1 to pane $2 at shares $3, $4 and drops it there.
drag() { hold "$1" $(at "$2" "$3" "$4"); release; }
shot() { [ -d /out ] && import -window "$W" /out/$1.png; }
# The focused pane's text still holds `$1` once something new is printed in it.
holds() { run "echo probe-$RANDOM"; grep -c "$1" $T/screen.txt 2>/dev/null | awk '{print ($1 > 0) ? "yes" : "no"}'; }
focus_x() { box pane-bar-focused 0 | cut -d' ' -f1; }
# Distinct colors at the start of the first text row of pane $1 (left of a prompt-end cursor):
# more than 2 once text is drawn there.
row_colors() {
  read X Y _ _ <<< "$(box pane "$1")"
  import -window "$W" -crop 150x14+$((X + 8))+$((Y + 42)) $T/row.png; convert $T/row.png -format %k info:
}
focus_y() { box pane-bar-focused 0 | cut -d' ' -f2; }
# Whether every control pane is as big in tmux as here (`$1`: `height` or `width`): the app
# dumps each pane's grid (`%id colsxrows`) beside the control tabs; waits for the layout to settle.
tmux_fits() {
  local ok id size
  for _ in $(seq 1 40); do
    ok=yes
    [ -s $T/cc.txt.sizes ] || ok=no
    while read -r id size; do
      if [ "$1" = height ]; then want=${size#*x}; got=$($L display -p -t "$id" '#{pane_height}')
      else want=${size%x*}; got=$($L display -p -t "$id" '#{pane_width}'); fi
      [ "$got" = "$want" ] || ok="no ($id $got here $want)"
    done < $T/cc.txt.sizes
    [ "$ok" = yes ] && break; sleep 0.25
  done
  echo "$ok"
}

start
run 'echo MARK-A-$((6*7))'
key ctrl+shift+s
run 'echo MARK-B-$((6*7))'
check two_panes "$(grep -c '^pane#' $T/layout.txt)" 2
read AX AY AW AH <<< "$(box pane 0)"; read BX BY BW BH <<< "$(box pane 1)"
shot 1-start

# 1. Right edge of B: B | A. The highlight covers B's right half while the button is held.
hold 0 $(at 1 0.92 0.5)
read ZX ZY ZW ZH <<< "$(box pane-drop-zone 0)"
# The probe measures inside the highlight's 2 px border.
check right_zone_is_b_right_half "$(( ZX > BX + BW / 2 - 6 && ZX < BX + BW / 2 + 6 && ZW < BW / 2 + 6 && ZW > BW / 2 - 6 ))" 1
shot 2-drag-right-zone
release
check no_highlight_after_drop "$(grep -c '^pane-drop-zone#' $T/layout.txt)" 0
check right_dock_moves_a_right "$(( $(focus_x) > BX - 4 ))" 1
check right_dock_keeps_two_columns "$(box pane 0 | cut -d' ' -f2) $(box pane 1 | cut -d' ' -f2)" "$AY $AY"
check moved_pane_keeps_its_scrollback "$(holds MARK-A-42)" yes
shot 3-docked-right

# 2. Top edge of B: A over B, full width each.
drag 1 0 0.5 0.08
read P0X P0Y P0W P0H <<< "$(box pane 0)"; read P1X P1Y P1W P1H <<< "$(box pane 1)"
check top_dock_stacks "$(( P0X == P1X && P0Y < P1Y && P0W > AW + BW / 2 ))" 1
check top_dock_puts_a_on_top "$(( $(focus_y) < P1Y ))" 1
check top_dock_halves "$(( P0H - P1H < 4 && P1H - P0H < 4 ))" 1
shot 4-docked-top

# 3. Bottom edge of B (now the lower pane): B over A.
drag 0 1 0.5 0.92
check bottom_dock_puts_a_below "$(( $(focus_y) > $(box pane 0 | cut -d' ' -f2) + 20 ))" 1
check bottom_dock_keeps_a_stack "$(box pane 0 | cut -d' ' -f1) $(box pane 1 | cut -d' ' -f1)" "$P0X $P0X"
check bottom_moved_pane_keeps_its_scrollback "$(holds MARK-A-42)" yes
shot 5-docked-bottom

# 4. Left edge of B (upper pane): A | B again.
drag 1 0 0.08 0.5
check left_dock_columns "$(box pane 0 | cut -d' ' -f2) $(box pane 1 | cut -d' ' -f2)" "$AY $AY"
check left_dock_puts_a_left "$(( $(focus_x) < $(box pane 1 | cut -d' ' -f1) ))" 1
shot 6-docked-left

# 5. Center of B: they swap places, B left, A right.
BEFORE=$(places)
hold 0 $(at 1 0.5 0.5)
read ZX ZY ZW ZH <<< "$(box pane-drop-zone 0)"
read BX BY BW BH <<< "$(box pane 1)"
check center_zone_is_all_of_b "$(( ZX - BX < 6 && BX - ZX < 6 && ZW - BW < 6 && BW - ZW < 6 ))" 1
shot 7-drag-center-zone
release
check swap_keeps_the_places "$(places)" "$BEFORE"
check swap_moves_a_right "$(( $(focus_x) > $(box pane 0 | cut -d' ' -f1) + 20 ))" 1
check swapped_pane_keeps_its_scrollback "$(holds MARK-A-42)" yes
shot 8-swapped

# 6. Escape while held: the drag ends, nothing moves, even once the button is released over B.
BEFORE=$(places); FOCUS=$(focus_x)
hold 1 $(at 0 0.92 0.5)
check zone_shown_before_escape "$(grep -c '^pane-drop-zone#' $T/layout.txt)" 1
xdotool key Escape; sleep 0.6
check escape_hides_the_zone "$(grep -c '^pane-drop-zone#' $T/layout.txt)" 0
shot 9-escaped
release
check escape_keeps_the_layout "$(places)" "$BEFORE"
check escape_keeps_the_focus "$(focus_x)" "$FOCUS"

# 7. Dropped on itself: nothing.
hold 1 $(at 1 0.3 0.6)
check no_zone_over_itself "$(grep -c '^pane-drop-zone#' $T/layout.txt)" 0
release
check self_drop_keeps_the_layout "$(places)" "$BEFORE"
check app_still_running "$(kill -0 $APP 2>/dev/null && echo yes)" yes
stop

# 8. tmux control mode: a window of two side-by-side panes; the drop asks tmux.
mkdir -p $T/local-tmux
L="env TMUX_TMPDIR=$T/local-tmux tmux"
$L new -d -s ctl -x 120 -y 40 -n one; $L split-window -h -t ctl:one
LEFT=$($L list-panes -t ctl:one -F '#{pane_left} #{pane_id}' | sort -n | head -1 | cut -d' ' -f2)
# Both panes print before the attach: their screens must show at once, before any new output.
sleep 0.5; $L send-keys -t ctl:one.0 'echo SHOWN-$((6*7))' Enter; $L send-keys -t ctl:one.1 'clear' Enter; sleep 0.5
export TMUX_TMPDIR=$T/local-tmux
start
key ctrl+shift+p; xdotool type --delay 20 'tmux: Attach in control mode'; sleep 0.4; key Return; sleep 0.8
xdotool type --delay 20 'ctl'; sleep 0.3; key Return
for _ in $(seq 1 100); do grep -q '^one:2' $T/cc.txt 2>/dev/null && break; sleep 0.2; done
check cc_two_panes "$(cat $T/cc.txt)" "one:2"
sleep 1
check cc_left_pane_shown_on_attach "$(( $(row_colors 0) > 2 ))" 1
check cc_right_pane_shown_on_attach "$(( $(row_colors 1) > 2 ))" 1
check cc_side_by_side_rows_fit_tmux "$(tmux_fits height)" yes
check cc_side_by_side_cols_fit_tmux "$(tmux_fits width)" yes
shot 10-tmux-attached
# The left pane dropped under the right one: tmux stacks them, the left pane at the bottom.
drag 0 1 0.5 0.92
for _ in $(seq 1 50); do [ "$($L list-panes -t ctl:one -F '#{pane_left}' | sort -u | wc -l)" = 1 ] && break; sleep 0.2; done
check cc_dock_in_tmux "$($L list-panes -t ctl:one -F '#{pane_left}' | sort -u | wc -l)" 1
check cc_moved_pane_at_bottom "$($L list-panes -t ctl:one -F '#{pane_top} #{pane_id}' | sort -n | tail -1 | cut -d' ' -f2)" "$LEFT"
sleep 0.8
read P0X P0Y _ _ <<< "$(box pane 0)"; read P1X P1Y _ _ <<< "$(box pane 1)"
check cc_layout_follows_tmux "$(( P0X == P1X && P0Y < P1Y ))" 1
check cc_still_two_panes "$(cat $T/cc.txt)" "one:2"
check cc_stacked_rows_fit_tmux "$(tmux_fits height)" yes
shot 11-tmux-docked
# Swap at the center: the moved pane goes back to the top.
drag 1 0 0.5 0.5
for _ in $(seq 1 50); do [ "$($L list-panes -t ctl:one -F '#{pane_top} #{pane_id}' | sort -n | head -1 | cut -d' ' -f2)" = "$LEFT" ] && break; sleep 0.2; done
check cc_swap_in_tmux "$($L list-panes -t ctl:one -F '#{pane_top} #{pane_id}' | sort -n | head -1 | cut -d' ' -f2)" "$LEFT"
shot 12-tmux-swapped
check cc_swapped_rows_fit_tmux "$(tmux_fits height)" yes
stop

# 9. The bar never shown: the stacked panes still fit. Always shown: a lone pane too.
HEADER=never start
key ctrl+shift+p; xdotool type --delay 20 'tmux: Attach in control mode'; sleep 0.4; key Return; sleep 0.8
xdotool type --delay 20 'ctl'; sleep 0.3; key Return
for _ in $(seq 1 100); do grep -q '^one:2' $T/cc.txt 2>/dev/null && break; sleep 0.2; done
check cc_never_bar_rows_fit_tmux "$(tmux_fits height)" yes
check cc_never_bar_no_bar "$(grep -c '^pane-bar-title#' $T/layout.txt)" 0
stop
$L kill-pane -t "$LEFT"
HEADER=always start
key ctrl+shift+p; xdotool type --delay 20 'tmux: Attach in control mode'; sleep 0.4; key Return; sleep 0.8
xdotool type --delay 20 'ctl'; sleep 0.3; key Return
for _ in $(seq 1 100); do grep -q '^one:1' $T/cc.txt 2>/dev/null && break; sleep 0.2; done
check cc_always_bar_shown "$(grep -c '^pane-bar-title#' $T/layout.txt)" 1
check cc_always_lone_rows_fit_tmux "$(tmux_fits height)" yes
check cc_always_lone_cols_fit_tmux "$(tmux_fits width)" yes
shot 13-tmux-lone-with-bar
stop
$L kill-server 2>/dev/null
check no_panics "$(grep -c panicked $T/app.log)" 0
exit $FAILED
