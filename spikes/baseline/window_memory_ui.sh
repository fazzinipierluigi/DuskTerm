#!/bin/bash
# The window opens as it last closed: size, position (X11) and maximized state are saved in the
# session file when the window closes, through the window manager's close (Alt+F4 in openbox,
# WM_DELETE_WINDOW) or the last tab's `exit`, and used at the next start. A size too large for
# the screen is clamped to it, a position off every screen is dropped, and a missing or invalid
# window table falls back to the default size without losing the stored tabs. A second and a
# third instance open cascaded 32 px apart from the first, and a closed one frees its place.
# With a top panel and a bottom dock (`strut_panel.py`, struts the window manager turns into
# `_NET_WORKAREA`) a restored window stays between them.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DUSKTERM_CONFIG_DIR=$T/dt-window DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
SESSION=$DUSKTERM_CONFIG_DIR/session.toml
Xvfb :99 -screen 0 1600x1000x24 >/dev/null 2>&1 & sleep 1
cat > $T/o.xml <<'EOF'
<openbox_config xmlns="http://openbox.org/3.4/rc">
  <keyboard><keybind key="A-F4"><action name="Close"/></keybind></keyboard>
</openbox_config>
EOF
openbox --config-file $T/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
printf 'version = 2\n[terminal]\ncursor_blink = false\n' > $DUSKTERM_CONFIG_DIR/config.toml
start() {
  duskterm >>$T/app.log 2>&1 & APP=$!
  W=""; for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
  sleep 1.5; xdotool windowfocus "$W" 2>/dev/null; sleep 0.3
}
size() { eval "$(xdotool getwindowgeometry --shell "$W")"; echo "${WIDTH}x${HEIGHT}"; }
place() { eval "$(xdotool getwindowgeometry --shell "$W")"; echo "${X},${Y}"; }
maximized() { xprop -id "$W" _NET_WM_STATE | grep -c '_NET_WM_STATE_MAXIMIZED_VERT'; }
# Waits up to 10 s for the app to exit.
gone() { for _ in $(seq 1 50); do kill -0 "$APP" 2>/dev/null || { echo yes; return; }; sleep 0.2; done; echo no; }
# Openbox takes the toggle form of _NET_WM_STATE; the two halves are sent apart.
toggle_max() { xdotool windowstate --toggle MAXIMIZED_VERT "$W"; sleep 0.6; xdotool windowstate --toggle MAXIMIZED_HORZ "$W"; sleep 1.5; }
saved() { sed -n "s/^$1 = //p" "$SESSION" | head -1; }

# --- first start: the default size, then a new size and place, closed by the window manager ---
start
check first_start_default "$(size)" 1280x800
xdotool windowsize "$W" 900 600; xdotool windowmove "$W" 120 90; sleep 1
SIZE1=$(size); PLACE1=$(place)
echo "before close: size=$SIZE1 place=$PLACE1"
key alt+F4
check wm_close_exits "$(gone)" yes
cat "$SESSION" 2>/dev/null | sed -n '/^\[window\]/,/^$/p'
check saved_width "$(saved width)" 900.0
check saved_height "$(saved height)" 600.0
check saved_not_maximized "$(saved maximized)" false

# --- reopens with that size and place ---
start
check reopen_size "$(size)" "$SIZE1"
check reopen_place "$(place)" "$PLACE1"

# --- maximized, closed with the last tab's exit: reopens maximized, restores to 900x600 ---
toggle_max
check maximized_now "$(maximized)" 1
xdotool type --delay 15 'exit'; key Return
check exit_closes "$(gone)" yes
check saved_maximized "$(saved maximized)" true
check saved_restore_width "$(saved width)" 900.0
start
check reopen_maximized "$(maximized)" 1
echo "maximized size=$(size)"
toggle_max
check unmaximize_restores "$(size)" "$SIZE1"
key alt+F4; check closed_again "$(gone)" yes
check saved_unmaximized "$(saved maximized)" false

# --- a size larger than the screen is clamped to it ---
sed -i 's/^width = .*/width = 3000.0/; s/^height = .*/height = 2400.0/; s/^x = .*/x = 0.0/; s/^y = .*/y = 0.0/' "$SESSION"
start
S=$(size); echo "clamped size=$S"
check too_large_clamped "$([ "${S%x*}" -le 1600 ] && [ "${S#*x}" -le 1000 ] && echo yes || echo no)" yes
key alt+F4; gone >/dev/null

# --- a place off every screen (monitor gone) opens on the screen at the saved size ---
sed -i 's/^width = .*/width = 900.0/; s/^height = .*/height = 600.0/; s/^x = .*/x = 4000.0/; s/^y = .*/y = 3000.0/' "$SESSION"
start
P=$(place); echo "off-screen place=$P"
check off_screen_size_kept "$(size)" 900x600
check off_screen_moved_on "$([ "${P%,*}" -lt 1600 ] && [ "${P#*,}" -lt 1000 ] && echo yes || echo no)" yes
xdotool type --delay 15 'cd /tmp'; key Return; sleep 0.8
key alt+F4; gone >/dev/null

# --- an invalid window table: default size, the stored tab comes back ---
check tab_saved "$(grep -c 'kind = "pane"' "$SESSION")" 1
sed -i 's/^width = .*/width = "wide"/' "$SESSION"
start
check invalid_falls_back "$(size)" 1280x800
check invalid_keeps_tabs "$(grep -c 'kind = "pane"' "$SESSION")" 1
key alt+F4; gone >/dev/null

# --- no window table at all (an older session file): the default size ---
sed -i '/^\[window\]/,/^$/d' "$SESSION"
start
check missing_falls_back "$(size)" 1280x800
key alt+F4; gone >/dev/null

# Replaces the session's window table.
window_table() {
  sed -i '/^\[window\]/,/^$/d' "$SESSION"
  printf '\n[window]\nwidth = %s\nheight = %s\nx = %s\ny = %s\n' "$1" "$2" "$3" "$4" >> "$SESSION"
}
# Starts one more instance and sets W to its window, the first one not in "$1".
start_next() {
  duskterm >>$T/app.log 2>&1 & LAST=$!
  W=""; for _ in $(seq 1 100); do
    for id in $(xdotool search --onlyvisible --class duskterm 2>/dev/null); do
      case " $1 " in *" $id "*) ;; *) W=$id ;; esac
    done
    [ -n "$W" ] && break; sleep 0.1
  done
  sleep 1.5
}
shift_by() { echo "$(( ${1%,*} + $2 )),$(( ${1#*,} + $2 ))"; }
# Where DuskTerm asked the window to open (WM_NORMAL_HINTS program position, GPUI patch 18):
# the window manager may still move a framed window, as openbox does for its own frame.
requested() { xprop -id "$W" WM_NORMAL_HINTS | sed -n 's/.*program specified location: \([0-9-]*\), \([0-9-]*\).*/\1,\2/p'; }

# --- a second instance opens cascaded from the first, a third further on ---
window_table 900.0 600.0 200.0 150.0
start; W1=$W; P1=$(place); APP1=$APP
check first_instance_place "$P1" "200,150"
start_next "$W1"; W2=$W; P2=$(place); R2=$(requested); APP2=$LAST
start_next "$W1 $W2"; W3=$W; P3=$(place); R3=$(requested); APP3=$LAST
echo "instances: placed $P1 $P2 $P3, asked $R2 $R3"
check second_instance_asks_cascaded "$R2" "232,182"
check third_instance_asks_cascaded "$R3" "264,214"
check second_instance_cascaded "$P2" "$(shift_by "$P1" 32)"
check third_instance_cascaded "$P3" "$(shift_by "$P1" 64)"
check second_instance_size "$(W=$W2 size)" 900x600
# The second closes: its slot is free again for the next one.
kill "$APP2"; sleep 1
start_next "$W1 $W3"; P4=$(place); APP4=$LAST
check freed_slot_reused "$P4" "$P2"
kill "$APP3" "$APP4"; sleep 1
W=$W1; APP=$APP1; xdotool windowfocus "$W"; sleep 0.3; key alt+F4; gone >/dev/null

# --- panels and docks: the restored window fits the work area ---
python3 /scripts/strut_panel.py 1600 1000 40 48 >/dev/null 2>&1 & PANEL=$!; sleep 1.5
WA=$(xprop -root _NET_WORKAREA | sed 's/.*= //' | awk -F', ' '{print $1","$2","$3","$4}')
check workarea_from_panels "$WA" "0,40,1600,912"
# As tall as the screen, saved at its top: below the panel, above the dock.
window_table 1200.0 1000.0 100.0 0.0
start
eval "$(xdotool getwindowgeometry --shell "$W")"; echo "tall: ${X},${Y} ${WIDTH}x${HEIGHT}"
xprop -id "$W" WM_NORMAL_HINTS
check tall_asks_below_panel "$(requested)" "100,40"
check tall_below_panel "$([ "$Y" -ge 40 ] && echo yes || echo no)" yes
check tall_above_dock "$([ $((Y + HEIGHT)) -le 952 ] && echo yes || echo no)" yes
key alt+F4; gone >/dev/null
# Saved behind the dock: moved up above it, its size kept.
window_table 800.0 600.0 300.0 700.0
start
echo "behind dock: $(place) $(size)"
check behind_dock_asks_above_it "$(requested)" "300,352"
check behind_dock_above_it "$(P=$(place); [ $(( ${P#*,} + 600 )) -le 952 ] && echo yes || echo no)" yes
check behind_dock_size "$(size)" 800x600
key alt+F4; gone >/dev/null
kill "$PANEL"

check app_did_not_panic "$(grep -c panicked $T/app.log)" 0
exit $FAILED
