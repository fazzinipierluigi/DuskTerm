#!/bin/bash
# Window and split resizes in real X11 with real keys, against what xterm.js (Tabby) does:
# a drag storm, maximize and restore, shrink and grow with soft-wrapped output, a scrolled-up
# view, a full-screen program on the alternate screen, splits, tiny sizes, and zsh with a
# two-line prompt and a right prompt. Sizes the programs see are read from their terminals with
# `stty -F`. Screenshots go to /out.
#
# zsh is not in the image: mount the host's with
#   DOCKER_EXTRA="-v /usr/bin/zsh:/usr/bin/zsh:ro -v /usr/lib/zsh:/usr/lib/zsh:ro -v /usr/share/zsh:/usr/share/zsh:ro"
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DUSKTERM_CONFIG_DIR=$T/dt-resize DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_SCREEN=$T/screen.txt DUSKTERM_TEST_TMUX=$T/cc.txt TMUX_TMPDIR=$T/tmux
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR" $T/t $T/tmux; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1600x1000x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > $T/o.xml; openbox --config-file $T/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
run() { xdotool type --delay 12 "$1"; xdotool key Return; sleep "${2:-0.6}"; }
shot() { import -window root "$T/$1.png"; [ -d /out ] && cp "$T/$1.png" "/out/$1.png"; }
# Pixels that differ between two screenshots inside the window.
# Bright (text) pixels in a region of a screenshot.
ink() { magick "$T/$1.png" -crop "$2" +repage -colorspace gray -threshold 50% -format '%[fx:int(mean*w*h)]' info: 2>/dev/null; }
differ() { compare -metric AE -crop "$3" "$T/$1.png" "$T/$2.png" null: 2>&1 | cut -d' ' -f1; }
size_of() { stty -F "$1" size 2>/dev/null | awk '{print $2 "x" $1}'; }
alive() { kill -0 "$APP" 2>/dev/null && echo yes || echo no; }
# Lines <tag>1..<tag>N each once and in order in the pane's text: no output lost or duplicated.
lines() { run "for i in \$(seq 1 $2); do printf \"$1%d %0140d\\n\" \$i 0; done" 1.5; }
numbers_intact() {
  grep -E "^$1[0-9]+ " "$T/screen.txt" | awk '{print $1}' | tr -d "$1" > $T/nums.txt
  awk -v n="$2" '$1 != NR {bad=1} END {print (!bad && NR == n) ? "yes" : "no(" NR ")"}' $T/nums.txt
}
cat > $T/winch.py <<'EOF'
import fcntl, signal, struct, sys, termios, time
log = open(sys.argv[1], "a", buffering=1)
def size():
    rows, cols = struct.unpack("hhhh", fcntl.ioctl(0, termios.TIOCGWINSZ, b"\0" * 8))[:2]
    return f"{cols}x{rows}"
signal.signal(signal.SIGWINCH, lambda *_: log.write(f"{time.monotonic():.3f} {size()}\n"))
log.write(f"start {size()}\n")
print("winch-ready", flush=True)
while True:
    time.sleep(1)
EOF
cat > /root/.bashrc <<'EOF'
tty >> /tmp/t/ttys
PS1='\w \$ '
EOF
# A steady cursor keeps screenshots of the same screen identical.
printf 'version = 1\n[terminal]\ncursor_blink = false\n[modules]\ntmux = true\n' > $DUSKTERM_CONFIG_DIR/config.toml
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowmove "$W" 0 0; xdotool windowfocus "$W"; sleep 2
TTY=$(head -1 $T/t/ttys)
geometry() { eval "$(xdotool getwindowgeometry --shell "$W")"; echo "${WIDTH}x${HEIGHT}"; }
# Where the window's client area is on the screen. GPUI places the window with static gravity,
# so after `windowmove 0 0` openbox's title bar is above the screen and the client is at 0,0;
# crops are taken from here, not from fixed screen pixels.
origin() { eval "$(xdotool getwindowgeometry --shell "$W")"; echo "+${X}+${Y}"; }
START=$(geometry); START_SIZE=$(size_of "$TTY"); SW=${START%x*}; SH=${START#*x}
O=$(origin); OX=${O#+}; OX=${OX%+*}; OY=${O##*+}
back() { xdotool windowsize "$W" "$SW" "$SH"; sleep "${1:-1.2}"; }
echo "window=$START$O pty=$START_SIZE"

# Output with soft-wrapped lines: each line is 150 cells, wider than the window.
lines a 120
check output_intact_at_start "$(numbers_intact a 120)" yes
shot resize-01-start

# --- drag storm: many sizes in a row, faster than frames ---
run "python3 $T/winch.py $T/winch.log" 1
for _ in $(seq 1 50); do grep -q '^start' $T/winch.log 2>/dev/null && break; sleep 0.1; done
for i in $(seq 0 39); do xdotool windowsize "$W" $((600 + i * 17 % 700)) $((400 + i * 13 % 450)); sleep 0.012; done
back 1.5
check storm_pty_final_size "$(size_of "$TTY")" "$START_SIZE"
check storm_program_saw_final_size "$(tail -1 $T/winch.log | cut -d' ' -f2)" "$START_SIZE"
echo "storm_winch=$(grep -vc '^start' $T/winch.log) distinct=$(grep -v '^start' $T/winch.log | cut -d' ' -f2 | sort -u | wc -l) span=$(awk '$1 != "start" {if (!a) a=$1; b=$1} END{printf "%.3f", b-a}' $T/winch.log)s"
key ctrl+c; sleep 0.5
check storm_alive "$(alive)" yes
check storm_output_intact "$(numbers_intact a 120)" yes
shot resize-02-after-storm

# --- maximize and restore through the window manager ---
run clear 0.8
lines b 120
shot resize-03-before-maximize
# Openbox takes the toggle form of _NET_WM_STATE, not the add form.
xdotool windowstate --toggle MAXIMIZED_VERT "$W"; xdotool windowstate --toggle MAXIMIZED_HORZ "$W"; sleep 1.5
MAX=$(geometry); MAX_SIZE=$(size_of "$TTY"); MO=$(origin)
echo "maximized window=$MAX$MO pty=$MAX_SIZE"
check maximize_grows_pty "$([ "${MAX_SIZE%x*}" -gt "${START_SIZE%x*}" ] && [ "${MAX_SIZE#*x}" -gt "${START_SIZE#*x}" ] && echo yes || echo no)" yes
shot resize-04-maximized
# Like xterm.js, the screen stays anchored to the bottom: rows the maximize adds come from
# scrollback above, so the prompt is on the last row and the band above it holds text.
MW=${MAX%x*}; MH=${MAX#*x}; MX=${MO#+}; MX=${MX%+*}; MY=${MO##*+}
check maximize_fills_from_scrollback "$([ "$(ink resize-04-maximized "${MW}x120+${MX}+$((MY + MH - 170))")" -gt 2000 ] && echo yes || echo no)" yes
xdotool windowstate --toggle MAXIMIZED_VERT "$W"; xdotool windowstate --toggle MAXIMIZED_HORZ "$W"; sleep 1.5
echo "restored window=$(geometry) pty=$(size_of "$TTY")"
check restore_pty_size "$(size_of "$TTY")" "$START_SIZE"
shot resize-05-restored
check maximize_restore_output_intact "$(numbers_intact b 120)" yes
# Restoring brings back the same screen: the rows the maximize pulled from scrollback go back.
check restore_same_screen "$(differ resize-03-before-maximize resize-05-restored "${START}${O}")" 0

# --- shrink and grow: soft-wrapped lines rewrap and come back ---
xdotool windowsize "$W" $((SW / 2)) "$SH"; sleep 1.2
shot resize-06-narrow
back
shot resize-07-wide-again
check shrink_grow_same_screen "$(differ resize-03-before-maximize resize-07-wide-again "${START}${O}")" 0
check shrink_grow_output_intact "$(numbers_intact b 120)" yes

# --- a view scrolled into history stays on the same lines ---
key shift+Page_Up; sleep 0.3
shot resize-08-scrolled
xdotool windowsize "$W" $((SW * 2 / 3)) $((SH * 3 / 4)); sleep 1
shot resize-09-scrolled-narrow
# The label of the top line ("b47 ") is the same while narrow: the view follows its content.
check scrolled_view_follows_content "$(differ resize-08-scrolled resize-09-scrolled-narrow 40x18+$((OX + 14))+$((OY + 53)))" 0
back
shot resize-09-scrolled-after
check scrolled_view_kept "$(differ resize-08-scrolled resize-09-scrolled-after "${START}${O}")" 0
key shift+End; sleep 0.3

# --- alternate screen: a full-screen program, resized, then quit ---
run clear 0.8
lines c 30
shot resize-10-before-vim
seq 1 200 | sed 's/^/vim line /' > $T/file.txt
run "vim -u NONE -i NONE $T/file.txt" 1.2
xdotool windowsize "$W" $((SW / 2)) $((SH / 2)); sleep 1.2
shot resize-11-vim-small
back
shot resize-12-vim-back
check vim_sees_size "$(size_of "$TTY")" "$START_SIZE"
key Escape; xdotool type ':q'; key Return; sleep 1
shot resize-13-after-vim
# The primary screen comes back as it was, apart from the new prompt line.
check alt_primary_restored "$(numbers_intact c 30)" yes

# --- splits: each pane gets its own size ---
key ctrl+shift+p; xdotool type --delay 15 'split right'; sleep 0.3; key Return; sleep 1.5
TTY2=$(sed -n 2p $T/t/ttys)
S1=$(size_of "$TTY"); S2=$(size_of "$TTY2")
echo "split left=$S1 right=$S2"
check split_left_narrower "$([ "${S1%x*}" -lt "${START_SIZE%x*}" ] && echo yes || echo no)" yes
check split_panes_own_size "$([ -n "$S2" ] && [ "${S2%x*}" -lt "${START_SIZE%x*}" ] && echo yes || echo no)" yes
xdotool windowsize "$W" 1560 960; sleep 1.5
B1=$(size_of "$TTY"); B2=$(size_of "$TTY2")
echo "split after grow left=$B1 right=$B2"
check split_grow_both "$([ "${B1%x*}" -gt "${S1%x*}" ] && [ "${B2%x*}" -gt "${S2%x*}" ] && [ "${B1#*x}" -gt "${S1#*x}" ] && echo yes || echo no)" yes
shot resize-14-split
run exit 1
check split_closed_alive "$(alive)" yes

# --- tiny sizes and back ---
back
run clear 0.8
lines d 40
for s in 120x80 60x60 200x100 90x300 "$START"; do xdotool windowsize "$W" ${s%x*} ${s#*x}; sleep 0.5; done
sleep 1
check tiny_alive "$(alive)" yes
echo "tiny back window=$(geometry) pty=$(size_of "$TTY")"
check tiny_output_intact "$(numbers_intact d 40)" yes
shot resize-15-tiny-back

# --- tmux control mode: the window follows the tab area, panes follow tmux's layout ---
tmux new -d -s rz -x 100 -y 30; tmux split-window -h -t rz
key ctrl+shift+p; xdotool type --delay 20 'tmux: Attach in control mode'; sleep 0.4; key Return; sleep 0.8
xdotool type --delay 20 'rz'; sleep 0.3; key Return
for _ in $(seq 1 100); do grep -q ':2' $T/cc.txt 2>/dev/null && break; sleep 0.2; done
tmux_size() { tmux display -p -t rz '#{window_width}x#{window_height}'; }
tmux_panes() { tmux list-panes -t rz -F '#{pane_width}x#{pane_height}' | paste -sd,; }
sleep 1; C1=$(tmux_size); P1=$(tmux_panes)
xdotool windowsize "$W" 1560 960; sleep 2
C2=$(tmux_size); P2=$(tmux_panes)
echo "tmux window $C1 -> $C2, panes $P1 -> $P2"
check tmux_window_follows "$([ "${C2%x*}" -gt "${C1%x*}" ] && [ "${C2#*x}" -gt "${C1#*x}" ] && echo yes || echo no)" yes
check tmux_panes_follow "$([ "$P2" != "$P1" ] && echo yes || echo no)" yes
shot resize-16-tmux-cc
back 2
check tmux_window_back "$(tmux_size)" "$C1"
key ctrl+shift+w; sleep 1

# --- zsh with a two-line prompt and a right prompt ---
if command -v zsh >/dev/null; then
  mkdir -p $T/zdot
  cat > $T/zdot/.zshrc <<'EOF'
setopt prompt_subst
PROMPT=$'%F{blue}~/projects/dusk%f${(l:$((COLUMNS-34)):: :)}%F{green}ok 12:00:00%f\n%F{magenta}>%f '
RPROMPT='[rp]'
EOF
  run "ZDOTDIR=$T/zdot exec zsh -i" 1.5
  run clear 0.8
  # A command line typed while narrow wraps; growing must not join its rows, since zsh redraws
  # from the rows it used before: xterm.js keeps them, and the output above stays.
  xdotool windowsize "$W" $((SW / 2)) "$SH"; sleep 1.2
  run 'echo marker-above' 0.6
  xdotool type --delay 12 'echo the quick brown fox jumps over the lazy dog and keeps running far away'
  sleep 0.5
  shot resize-17-zsh-narrow-typed
  back
  shot resize-18-zsh-wide
  xdotool windowsize "$W" $((SW / 2)) "$SH"; sleep 1.2
  shot resize-19-zsh-narrow-again
  back
  key Return; sleep 0.6
  check zsh_output_above_kept "$(grep -c '^marker-above$' $T/screen.txt)" 1
  check zsh_command_ran "$(grep -c '^the quick brown fox' $T/screen.txt)" 1
  cp $T/screen.txt /out/zsh-screen.txt 2>/dev/null
else
  echo "zsh: skipped (not mounted)"
fi
kill $APP 2>/dev/null
check app_did_not_panic "$(grep -c panicked $T/app.log)" 0
exit $FAILED
