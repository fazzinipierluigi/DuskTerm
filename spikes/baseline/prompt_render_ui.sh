#!/bin/bash
# A powerline prompt like the owner's powerlevel10k one (separators U+E0B0-E0B3 on color 236,
# U+2714 in color 70, a right prompt at the right edge, an OSC title with "~") in real X11 with
# real keys. Checks the separator color, the check mark color, the PTY width after the window
# grows to the screen, and the tab title ellipsis. Screenshots go to /out.
#
# The image's DejaVu fonts cover U+2714 and hide the color emoji fallback, so they are removed
# here; /hostfonts may hold the owner's monochrome fallbacks (Adwaita Mono, Noto Sans Symbols 2).
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x700 DUSKTERM_CONFIG_DIR=$T/dt-prompt DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
rm -f /usr/share/fonts/TTF/DejaVu*
if [ -d /hostfonts ]; then mkdir -p /usr/share/fonts/host && cp /hostfonts/* /usr/share/fonts/host/; fi
Xvfb :99 -screen 0 1600x1000x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
shot() { import -window root "$T/$1.png"; [ -d /out ] && cp "$T/$1.png" "/out/$1.png"; }
# Pixels of an exact color in a region of the last screenshot.
pixels() { convert "$T/$1.png" -crop "$2" +repage -fill black +opaque "$3" -fill white -opaque "$3" -format '%[fx:int(mean*w*h)]' info: 2>/dev/null; }
cat > /root/.bashrc <<'EOF'
dt_prompt() {
  local cols; cols=$(tput cols)
  echo "$cols" >> /tmp/cols.log
  printf '\e]0;gigi@Phoenix:~/Scrivania/Projects/DuskTerm\a'
  local right=$' \e[38;5;236m\e[48;5;236;38;5;70m ✔ \e[38;5;244m\e[38;5;66m 22:17:51 \e[0m'
  printf '\e7\e[%dG%s\e8' $((cols - 16)) "$right"
}
PROMPT_COMMAND=dt_prompt
PS1=$'\[\e[48;5;236;38;5;31m\] ~/Scrivania/Projects/\[\e[1m\]DuskTerm\[\e[22;38;5;244m\] \[\e[38;5;76m\] develop \[\e[0;38;5;236m\]\[\e[0m\] '
EOF
printf 'version = 1\n' > $DUSKTERM_CONFIG_DIR/config.toml
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowmove "$W" 0 0; xdotool windowfocus "$W"; sleep 2
key Return; key Return; sleep 1
shot before-maximize
# The 256-color palette: 236 is #303030. Separators drawn in 236 on the
# terminal background keep 236 when they are not lifted for contrast.
eval "$(xdotool getwindowgeometry --shell "$W")"
# The left prompt's last separator (U+E0B0 after "develop") sits in this box on the first row.
SEP=$(pixels before-maximize "10x18+359+77" '#303030')
check separator_keeps_segment_color "$([ "${SEP:-0}" -gt 20 ] && echo yes || echo no)" yes
# The check mark is in the right half; the minimum contrast may lighten color 70, so any
# clearly green pixel counts. The color emoji font draws it gray.
GREEN=$(magick "$T/before-maximize.png" -crop "$((WIDTH / 2))x60+$((WIDTH / 2))+70" +repage -fx '(g > r + 0.2 && g > b + 0.2) ? 1 : 0' -format '%[fx:int(mean*w*h)]' info: 2>/dev/null)
echo "green_pixels=$GREEN"
check check_mark_is_green "$([ "${GREEN:-0}" -gt 20 ] && echo yes || echo no)" yes
# Grow the window to the screen through the window manager, as a maximize does.
BEFORE_COLS=$(tail -1 /tmp/cols.log)
xdotool windowsize "$W" 1600 960
sleep 1.5
eval "$(xdotool getwindowgeometry --shell "$W")"
echo "maximized=${WIDTH}x${HEIGHT} cols_before=$BEFORE_COLS"
key Return; key Return; sleep 1
shot after-maximize
AFTER_COLS=$(tail -1 /tmp/cols.log)
echo "cols_log=$(tr '\n' ' ' < /tmp/cols.log)"
check pty_grew_with_window "$([ "$AFTER_COLS" -gt "$BEFORE_COLS" ] && echo yes || echo no)" yes
# The long title ends in an ellipsis, as Tabby: the last glyph's ink sits on the baseline of
# "Phoenix". Without truncation the title is clipped inside "~", whose ink floats above it.
ink() { magick "$T/after-maximize.png" -crop "$1" +repage -colorspace gray -threshold 45% -format '%@' info: 2>/dev/null; }
bottom() { echo "$1" | awk -F'[x+]' '{print $2 + $4 - 1}'; }
TITLE=$(ink 175x26+40+29); RIGHT=$(echo "$TITLE" | awk -F'[x+]' '{print 40 + $3 + $1 - 1}')
BASE=$(bottom "$(ink 50x26+90+29)"); LAST=$(bottom "$(ink 6x26+$((RIGHT - 5))+29)")
echo "title_ink=$TITLE baseline=$BASE last_glyph_bottom=$LAST"
check title_ends_in_ellipsis "$([ $((LAST - BASE)) -ge -1 ] && [ $((LAST - BASE)) -le 1 ] && echo yes || echo no)" yes
kill $APP 2>/dev/null
exit $FAILED
