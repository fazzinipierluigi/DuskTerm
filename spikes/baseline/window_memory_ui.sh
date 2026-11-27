#!/bin/bash
# The window opens as it last closed: size, position (X11) and maximized state are saved in the
# session file when the window closes, through the window manager's close (Alt+F4 in openbox,
# WM_DELETE_WINDOW) or the last tab's `exit`, and used at the next start. A size too large for
# the screen is clamped to it, a position off every screen is dropped, and a missing or invalid
# window table falls back to the default size without losing the stored tabs.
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

check app_did_not_panic "$(grep -c panicked $T/app.log)" 0
exit $FAILED
