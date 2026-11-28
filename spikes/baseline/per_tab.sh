#!/bin/bash
# Per-tab memory in duskterm-smoke: Anonymous growth over 20 tabs opened with real ctrl+shift+t, / 20.
# Usage (in the container): per_tab.sh <runs> [fixture]; with a fixture each new tab cats it.
# From the repo root, with a release build and the fixture phase1.py writes (fixture-10k-200.txt):
#   docker run --rm --network none -v $PWD/target/release/duskterm:/usr/local/bin/duskterm:ro \
#     -v $PWD/spikes/baseline/per_tab.sh:/t.sh:ro -v <scratch>/fixture-10k-200.txt:/fixture.txt:ro \
#     duskterm-smoke bash /t.sh 5 [/fixture.txt]
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/sh XDG_RUNTIME_DIR=/tmp/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=/tmp/dt-tab DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
printf 'version = 2\n[terminal]\ncursor_blink = false\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
anon() { awk '/^Anonymous:/{print $2}' /proc/$1/smaps_rollup; }
for run in $(seq 1 "$1"); do
  rm -f "$DUSKTERM_CONFIG_DIR/session.toml"
  duskterm >/tmp/app.log 2>&1 & APP=$!
  for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
  xdotool windowfocus "$W"; sleep 3
  [ -n "$2" ] && { xdotool type --delay 5 "cat $2"; xdotool key Return; sleep 4; }
  BEFORE=$(anon $APP)
  for t in $(seq 1 20); do
    xdotool key --clearmodifiers ctrl+shift+t; sleep 0.8
    [ -n "$2" ] && { xdotool type --delay 5 "cat $2"; xdotool key Return; sleep 3; }
  done
  sleep 4
  AFTER=$(anon $APP); SHELLS=$(pgrep -P $APP -c)
  echo "run $run: before=$BEFORE after=$AFTER children=$SHELLS per_tab_kb=$(( (AFTER - BEFORE) / 20 ))"
  kill $APP; wait $APP 2>/dev/null; sleep 1
done
