#!/bin/bash
# 500 MB `cat` in a tmux control-mode pane against a plain pane, in the smoke container (Xvfb).
# Not a `_ui` flow (run_flows.sh runs it only when named: FLOWS=tmux_cat). Each run waits for a
# trigger file, cats the file, then prints an OSC 9 notice: the time is from the trigger to
# DuskTerm recording that notice (DUSKTERM_TEST_NOTICES), so it counts every byte reaching
# DuskTerm's grid, through tmux for the control pane. `tmux_done` is when the `cat` itself ended.
# The control pane is opened by restoring a saved control tab, so no key is typed. Prints one
# line per run and a median per kind; the app logs `%pause` at debug.
T=/tmp
RUNS=${RUNS:-5}
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1960x1000 DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_TMUX=$T/cc.txt
export DUSKTERM_TEST_NOTICES=$T/notices.txt DUSKTERM_LOG=warn,duskterm::tmux_control=debug
mkdir -p "$XDG_RUNTIME_DIR" $T/cat-tmux; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 2000x1100x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
# phase1.py's 500 MB file: 119 printable characters and a newline per line.
LINE=$(python3 -c 'print("".join(chr(33 + (i * 7) % 94) for i in range(119)))')
yes "$LINE" | head -c $((500 * 1024 * 1024)) > $T/big
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; }
now() { date +%s%N; }
# The pane's script: wait for the trigger, cat, mark the end for tmux and for DuskTerm.
SCRIPT="while [ ! -e $T/go ]; do sleep 0.01; done; cat $T/big; touch $T/done; printf '\\033]9;END-%s\\007' 42; exec sleep 600"
L="env TMUX_TMPDIR=$T/cat-tmux tmux"
# Times one run of the app started by "$@": prints "<seconds to DuskTerm> <seconds to cat end>".
measure() {
  local start end done_at
  rm -f $T/go $T/done $T/notices.txt
  start=$(now); touch $T/go
  for _ in $(seq 1 6000); do grep -q 'END-42' $T/notices.txt 2>/dev/null && break; [ -z "$done_at" ] && [ -e $T/done ] && done_at=$(now); sleep 0.02; done
  end=$(now); [ -z "$done_at" ] && done_at=$end
  grep -q 'END-42' $T/notices.txt 2>/dev/null || { echo "timeout"; return; }
  awk -v s="$start" -v e="$end" -v d="$done_at" 'BEGIN { printf "%.2f %.2f\n", (e - s) / 1e9, (d - s) / 1e9 }'
}
for run in $(seq 1 "$RUNS"); do
  # Plain pane.
  rm -rf $T/cfg-plain; mkdir -p $T/cfg-plain
  DUSKTERM_CONFIG_DIR=$T/cfg-plain duskterm -e sh -c "$SCRIPT" >$T/plain.log 2>&1 & APP=$!; window; sleep 1
  echo "plain run=$run seconds tmux_done: $(measure)"
  kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null
  # Control pane: a session whose one window runs the script, attached by restoring its tab.
  rm -rf $T/cfg-cc; mkdir -p $T/cfg-cc
  printf 'version = 1\n[modules]\ntmux = true\n' > $T/cfg-cc/config.toml
  printf 'version = 1\nactive = 0\n[[tabs]]\n[tabs.layout]\nkind = "pane"\n[tabs.layout.pane]\n[tabs.tmux]\nsession = "bench"\n' > $T/cfg-cc/session.toml
  $L kill-server 2>/dev/null; $L new -d -s bench -x 200 -y 50 -n cat "$SCRIPT"
  rm -f $T/cc.txt
  DUSKTERM_CONFIG_DIR=$T/cfg-cc TMUX_TMPDIR=$T/cat-tmux duskterm >$T/cc.log 2>&1 & APP=$!; window
  for _ in $(seq 1 100); do grep -q '^cat:1' $T/cc.txt 2>/dev/null && break; sleep 0.1; done
  grep -q '^cat:1' $T/cc.txt 2>/dev/null || { echo "control run=$run: FAIL (no control tab)"; tail -5 $T/cc.log; }
  sleep 1
  echo "control run=$run seconds tmux_done: $(measure) pauses: $(grep -c 'tmux paused a pane' $T/cc.log)"
  kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null
  $L kill-server 2>/dev/null
  # tmux alone: a control client that throws the stream away, for tmux's own ceiling.
  for _ in $(seq 1 50); do $L has-session 2>/dev/null || break; sleep 0.1; done; sleep 0.5
  $L new -d -s bench -x 200 -y 50 -n cat "$SCRIPT"
  sleep 600 | env TMUX_TMPDIR=$T/cat-tmux script -qec "tmux -CC attach -t =bench" /dev/null >/dev/null 2>&1 & CLI=$!
  sleep 1; rm -f $T/done; start=$(now); touch $T/go
  for _ in $(seq 1 6000); do [ -e $T/done ] && break; sleep 0.02; done
  echo "tmux_only run=$run seconds: $(awk -v s="$start" -v e="$(now)" 'BEGIN { printf "%.2f\n", (e - s) / 1e9 }')"
  # The client and the `sleep` that holds its input open both go.
  $L kill-server 2>/dev/null; pkill -KILL -x script; pkill -f '^sleep 600$'; wait "$CLI" 2>/dev/null
done
