#!/bin/bash
# Every UI surface at small window sizes, in English and Italian (Italian strings are longer):
# the tab bar, the connection toolbar, a pane notice, the stats bar, the command palette, the
# profile selector, every settings page, and the harness cards (install, connect, acceleration).
# Each screenshot goes to /out as <lang>-<size>-<surface>.png. Where the app reports a
# container's bounds (DUSKTERM_TEST_LAYOUT), the strip just outside each container edge must
# hold no text pixels: text that bleeds out of its box lands there.
# Needs the telnet_server example (for a connection toolbar).
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_DUMP=$T/dump.txt DUSKTERM_TEST_HARNESS=$T/harness.txt DUSKTERM_TEST_LAYOUT=$T/layout.txt
mkdir -p "$XDG_RUNTIME_DIR" $T/bin; chmod 700 "$XDG_RUNTIME_DIR"
fake() { cat > "$1"; chmod +x "$1"; }
fake $T/bin/claude <<'SH'
#!/bin/sh
case "$1" in
  --version) echo '2.1.211 (Claude Code)' ;;
  *) exec sh ;;
esac
SH
fake $T/bin/npm <<'SH'
#!/bin/sh
exec sh
SH
export PATH=$T/bin:$PATH
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > $T/o.xml; openbox --config-file $T/o.xml >/dev/null 2>&1 & sleep 1
telnet_server 2323 $T/tel.log >/dev/null 2>&1 &
FAILED=0
CHECK=1
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.5; }
pick() { xdotool type --delay 20 "$1"; sleep 0.5; key Return; sleep 0.8; }
palette() { key ctrl+shift+p; pick "$1"; }
wait_in() { for _ in $(seq 1 75); do grep -qF -- "$2" "$1" 2>/dev/null && return 0; sleep 0.2; done; return 1; }
selected() { for _ in 1 2 3 4 5; do v=$(sed -n 's/^selected=//p' $T/dump.txt 2>/dev/null); [ -n "$v" ] && break; sleep 0.2; done; echo "$v"; }
geometry() { eval "$(xdotool getwindowgeometry --shell "$W")"; echo "${WIDTH}x${HEIGHT}"; }
# Text pixels in a region: pixels far from the median of their row neighbours. Text strokes
# change along a row; the edges of a highlighted row or of a band do not.
ink() {
  magick "$1" -crop "$2" +repage -colorspace gray \
    \( +clone -statistic median 7x1 \) -compose difference -composite -threshold 20% \
    -format '%[fx:int(mean*w*h)]' info: 2>/dev/null
}
# Every container the app drew in the last frame (DUSKTERM_TEST_LAYOUT: name x y width height
# padding) keeps its text off its right inner padding: text that bleeds out of its box, or is
# cut at its edge, crosses that strip. The strip leaves 2 px at each side of the padding (the
# border, the edge of a highlighted row) and 4 px at the top and bottom (rounded corners).
bleed() {
  local png=$1 name=$2 bad="" box x y w h pad
  [ -s $T/layout.txt ] || { echo "$name: no containers"; return; }
  while read -r box x y w h pad; do
    x=${x%.*}; y=${y%.*}; w=${w%.*}; h=${h%.*}; pad=${pad%.*}
    local sw=$((pad - 4)) sh=$((h - 8))
    [ "$sw" -ge 2 ] && [ "$sh" -ge 4 ] && [ "$w" -gt "$pad" ] || continue
    local n; n=$(ink "$png" "${sw}x${sh}+$((x + w - pad + 2))+$((y + 4))")
    [ "${n:-0}" -gt 3 ] && bad="$bad $box=$n"
  done < $T/layout.txt
  if [ -n "$bad" ]; then echo "$name: FAIL (text in the edge padding of:$bad)"; FAILED=1; else echo "$name: ok ($(cut -d' ' -f1 $T/layout.txt | tr '\n' ' '))"; fi
}
# A screenshot of the window's content (the window manager's frame left out), checked when the
# layout hook reports containers.
shot() {
  sleep 0.8
  eval "$(xdotool getwindowgeometry --shell "$W")"
  # The app empties the file at the start of each frame: wait for a complete one.
  for _ in $(seq 1 10); do [ -s $T/layout.txt ] && break; sleep 0.1; done
  import -window root "$T/s.png"
  magick "$T/s.png" -crop "${WIDTH}x${HEIGHT}+${X}+${Y}" +repage "$T/$1.png"
  [ -d /out ] && cp "$T/$1.png" "/out/$1.png"
  [ -n "$CHECK" ] && bleed "$T/$1.png" "$1"
}

for lang in en-US it-IT; do
  export DUSKTERM_CONFIG_DIR=$T/dt-$lang; mkdir -p $DUSKTERM_CONFIG_DIR
  if [ $lang = it-IT ]; then
    L_MANAGE='Harness IA: Gestisci'; L_INSTALL='npm'; L_CONNECT='Collega'; L_LAUNCH='Avvia'
  else
    L_MANAGE='AI harnesses: Manage'; L_INSTALL='npm'; L_CONNECT='Connect to'; L_LAUNCH='Launch'
  fi
  cat > $DUSKTERM_CONFIG_DIR/config.toml <<EOF
version = 2
[general]
language = "$lang"
[terminal]
cursor_blink = false
[modules]
harness = true
stats = true
[module_settings.stats]
side = "bottom"
interval_s = 1
items = [{metric = "cpu"}, {metric = "ram"}, {metric = "disk"}, {metric = "net"}, {metric = "swap"}, {metric = "uptime"}]
[module_settings.harness.accel.claude-code]
cpu_priority = "high"
[[profiles]]
id = "router"
name = "router box in the server room on the second floor"
[profiles.telnet]
host = "127.0.0.1"
port = 2323
EOF
  duskterm >$T/app-$lang.log 2>&1 & APP=$!
  for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
  xdotool windowmove "$W" 0 0; xdotool windowfocus "$W"; sleep 1.5
  # Tabs with long titles, and a telnet tab for the connection toolbar.
  xdotool type --delay 10 "printf '\\033]0;a rather long tab title that does not fit anywhere\\007'"; key Return
  key ctrl+shift+e; pick 'router'; sleep 1
  key ctrl+shift+t; sleep 1
  xdotool type --delay 10 "printf '\\033]0;another quite long title for the third tab\\007'"; key Return
  for size in 800x500 640x400 min; do
    if [ $size = min ]; then xdotool windowsize "$W" 100 100; else xdotool windowsize "$W" ${size%x*} ${size#*x}; fi
    sleep 1.5
    S=$lang-$size
    echo "$S window=$(geometry)"
    xdotool type --delay 10 "printf '\\033]777;notify;A notice with a long title;and a body that is long enough to wrap\\033\\\\'"; key Return
    shot $S-main
    key alt+2; shot $S-toolbar; key alt+3
    key ctrl+shift+p; xdotool type --delay 20 'se'; shot $S-palette; key Escape
    key ctrl+shift+e; shot $S-selector; key Escape
    key ctrl+comma; sleep 1
    first=$(selected); n=0
    while :; do
      cur=$(selected); shot "$S-settings-$(printf %02d $n)-$(echo "$cur" | tr -c 'A-Za-z0-9\n' '_')"
      key Tab; n=$((n + 1))
      for _ in $(seq 1 50); do now=$(selected); [ -n "$now" ] && [ "$now" != "$cur" ] && break; sleep 0.1; done
      [ "$(selected)" = "$first" ] || [ $n -ge 40 ] && break
    done
    key Escape; sleep 0.5
    : > $T/harness.txt; palette "$L_MANAGE"; pick 'Gemini'; pick "$L_INSTALL"
    if wait_in $T/harness.txt 'card '; then shot $S-card-install; else echo "$S-card-install: FAIL (no card)"; FAILED=1; fi; key Escape
    : > $T/harness.txt; palette "$L_MANAGE"; pick 'Claude Code'; pick "$L_CONNECT"
    if wait_in $T/harness.txt 'card '; then shot $S-card-connect; else echo "$S-card-connect: FAIL (no card)"; FAILED=1; fi; key Escape
    : > $T/harness.txt; palette "$L_MANAGE"; pick 'Claude Code'; pick "$L_LAUNCH"
    if wait_in $T/harness.txt 'card '; then shot $S-card-accel; else echo "$S-card-accel: FAIL (no card)"; FAILED=1; fi; key Escape
  done
  check "$lang-app_did_not_panic" "$(grep -c panicked $T/app-$lang.log)" 0
  kill $APP 2>/dev/null; sleep 1
done
exit $FAILED
