#!/bin/bash
# Manual check with the network (owner allowed public reads): choose the Hack Nerd Font in the
# picker, wait for the download and check it is installed, saved and drawn. Not part of CI.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-font DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_DUMP=$T/dump.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
printf 'version = 1\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 0.5
key ctrl+comma; key Tab; key Return
for _ in $(seq 1 100); do grep -q '^picker=open' $T/dump.txt && break; sleep 0.2; done
check catalog_cached "$(ls $DUSKTERM_CONFIG_DIR/fonts/catalog.json 2>/dev/null | wc -l)" 1
xdotool type --delay 30 'Hack'; sleep 0.5; key Return
for _ in $(seq 1 600); do grep -q 'font_family' "$CONFIG" && break; sleep 0.5; done
grep -o 'font_family = .*' "$CONFIG"
check hack_saved "$(grep -c 'font_family = "Hack Nerd Font Mono"' "$CONFIG")" 1
check only_mono_files "$(ls $DUSKTERM_CONFIG_DIR/fonts/Hack | grep -vc -e 'NerdFontMono-' -e family.txt)" 0
key Escape; xdotool type --delay 20 'echo ligatures -> != ===   icons:  '; key Return; sleep 1
[ -d /out ] && import -window root /out/font-hack.png
[ "$FAILED" -ne 0 ] && { cat $T/dump.txt; tail -5 $T/app.log; }
kill "$APP" 2>/dev/null
exit $FAILED
