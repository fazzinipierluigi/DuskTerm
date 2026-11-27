#!/bin/bash
# tmux module with real X11 input: a local session made from the palette, detached, attached
# again from the profile selector; then a session on an SSH host (the test server, which runs
# tmux commands for real, on a terminal when one is asked), detached and attached again from the
# palette's list of that host's sessions; then control mode, here and over SSH (windows as tabs,
# panes as splits, both ways, detach on close, reconnect); last, "tmux is not installed" without
# tmux on PATH.
# tmux is in the smoke image (spikes/baseline/smoke-image/Dockerfile), nothing is mounted. The
# app's tmux and the server's use separate sockets (TMUX_TMPDIR), so "local" and "remote" are
# two servers. Waits poll the screen dump and the server log.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-tmux DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_SCREEN=$T/screen.txt DUSKTERM_TEST_DUMP=$T/dump.txt DUSKTERM_TEST_NOTICE=$T/notice.txt DUSKTERM_TEST_TABS=$T/tabs.txt DUSKTERM_TEST_TMUX=$T/cc.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR" $T/local-tmux $T/remote-tmux; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.6; }
palette() { key ctrl+shift+p; xdotool type --delay 20 "$1"; sleep 0.4; key Return; sleep 0.8; }
# Waits up to 20 s for `file` to hold `pattern`; 0 when it does.
wait_in() { for _ in $(seq 1 100); do grep -qF -- "$2" "$1" 2>/dev/null && return 0; sleep 0.2; done; return 1; }
lsl() { TMUX_TMPDIR=$T/local-tmux tmux ls -F '#{session_name}' 2>/dev/null | paste -sd,; }
lsr() { TMUX_TMPDIR=$T/remote-tmux tmux ls -F '#{session_name}' 2>/dev/null | paste -sd,; }
# Waits up to 20 s for the clients attached to the sessions of socket dir `$1` to be `$2`.
clients() { for _ in $(seq 1 100); do n=$(TMUX_TMPDIR=$1 tmux ls -F '#{session_attached}' 2>/dev/null | paste -sd,); [ "$n" = "$2" ] && break; sleep 0.2; done; echo "$n"; }
printf 'version = 1\n[ssh]\nverify_host_keys = false\n[terminal]\ncursor_blink = false\n[modules]\ntmux = true\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2242\nuser = "dusk"\n' > $DUSKTERM_CONFIG_DIR/config.toml
DT_TEST_DROP_FILE=$T/drop TMUX_TMPDIR=$T/remote-tmux test_server 2242 $T/ssh.log $T/hostkey & SRV=$!; sleep 0.5
TMUX_TMPDIR=$T/local-tmux duskterm >$T/app.log 2>&1 & APP=$!; window

# --- Local: new session from the palette, detach, attach from the profile selector ---
palette 'tmux: New session'
xdotool type --delay 20 'work'; key Return
wait_in $T/screen.txt '[work]'; check local_session_opened "$?" 0
xdotool type --delay 20 'echo MARK-LOCAL-$((6*7))'; key Return
wait_in $T/screen.txt 'MARK-LOCAL-42'; check local_marker_shown "$?" 0
check local_session_exists "$(lsl)" work
key ctrl+b; key d
check local_detached "$(clients $T/local-tmux 0)" 0
rm -f $T/screen.txt
key ctrl+shift+e; xdotool type --delay 20 'tmux: work'; sleep 0.5
wait_in $T/dump.txt 'tmux|tmux: work'; check selector_lists_session "$?" 0
key Return
wait_in $T/screen.txt 'MARK-LOCAL-42'; check selector_attach_shows_marker "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/tmux_local.png
check local_still_one_session "$(lsl)" work
check local_attached_again "$(clients $T/local-tmux 1)" 1
key ctrl+b; key d
check local_detached_again "$(clients $T/local-tmux 0)" 0
# An unnamed session gets a generated name, so a reconnect could find it again.
palette 'tmux: New session'; key Return
for _ in $(seq 1 50); do lsl | grep -q 'dt-' && break; sleep 0.2; done
lsl | grep -Eq '^(dt-[0-9a-f]{6},work|work,dt-[0-9a-f]{6})$'; check unnamed_session_is_named "$?" 0
key ctrl+b; key d
check unnamed_detached "$(clients $T/local-tmux 0,0)" 0,0
LOCALS=$(lsl)

# --- SSH: a session on the host, quoted, detached, attached from the palette ---
key ctrl+shift+e; xdotool type --delay 15 'lab'; sleep 0.3; key Return; sleep 1.5
xdotool type --delay 15 'pw'; key Return
wait_in $T/screen.txt 'ssh-ok$'; check ssh_shell "$?" 0
SSH_TAB=$(cat $T/tabs.txt)
palette 'tmux: New session'
xdotool type --delay 20 "far x'y"; key Return; sleep 1.5
xdotool type --delay 15 'pw'; key Return
wait_in $T/ssh.log "exec-pty:tmux new -A -s 'far x'\\''y'"; check host_new_is_quoted "$?" 0
wait_in $T/screen.txt "[far x'y]"; check host_session_opened "$?" 0
xdotool type --delay 20 'echo MARK-FAR-$((6*7))'; key Return
wait_in $T/screen.txt 'MARK-FAR-42'; check host_marker_shown "$?" 0
check host_session_exists "$(lsr)" "far x'y"
check host_is_not_local "$(lsl)" "$LOCALS"
# A dropped connection under the tmux tab (the server drops every connection, as a network
# failure would): reconnecting attaches to the same session.
touch $T/drop; for _ in $(seq 1 50); do [ -e $T/drop ] || break; sleep 0.2; done; sleep 1
rm -f $T/screen.txt
key Return; sleep 1.5
xdotool type --delay 15 'pw'; key Return
for _ in $(seq 1 100); do [ "$(grep -c "^exec-pty:tmux new -A -s 'far x'" $T/ssh.log)" -ge 2 ] && break; sleep 0.2; done
check reconnect_runs_the_command_again "$(grep -c "^exec-pty:tmux new -A -s 'far x'" $T/ssh.log)" 2
wait_in $T/screen.txt 'MARK-FAR-42'; R=$?; check reconnect_shows_same_session "$R" 0
[ -d /out ] && import -window root /out/tmux_reconnect.png
[ "$R" -ne 0 ] && { echo "--- screen after reconnect"; cat $T/screen.txt; echo "---"; }
check reconnect_keeps_one_session "$(lsr)" "far x'y"
key ctrl+b; key d
check host_detached "$(clients $T/remote-tmux 0)" 0
wait_in $T/ssh.log 'exec-closed'; check host_detach_closes_channel "$?" 0
rm -f $T/screen.txt
# The lab tab's connection was dropped too: reconnect it first.
key "alt+$SSH_TAB"; key Return; sleep 1.5
xdotool type --delay 15 'pw'; key Return
wait_in $T/screen.txt 'ssh-ok$'; check lab_tab_reconnected "$?" 0
palette 'tmux: Attach session'
xdotool type --delay 20 'far'; sleep 0.3; key Return; sleep 1.5
xdotool type --delay 15 'pw'; key Return
wait_in $T/ssh.log "exec:exec sh -c 'command -v tmux"; check host_listed_without_terminal "$?" 0
wait_in $T/ssh.log "exec-pty:tmux attach -t '=far x'\\''y'"; check host_attach_is_quoted "$?" 0
wait_in $T/screen.txt 'MARK-FAR-42'; check host_attach_shows_marker "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/tmux_ssh.png
check host_attached_again "$(clients $T/remote-tmux 1)" 1
key ctrl+b; key d
check host_detached_again "$(clients $T/remote-tmux 0)" 0
check host_still_one_session "$(lsr)" "far x'y"
kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null

# --- Restored tabs open the plain profile: the SSH tabs come back with the login shell ---
EXECS=$(grep -c '^exec-pty:' $T/ssh.log); rm -f $T/screen.txt
TMUX_TMPDIR=$T/local-tmux duskterm >$T/app2.log 2>&1 & APP=$!; window
for _ in 1 2 3 4; do grep -qF 'ssh-ok$' $T/screen.txt 2>/dev/null && break; sleep 2; xdotool type --delay 15 'pw'; key Return; done
wait_in $T/screen.txt 'ssh-ok$'; check restored_tab_is_the_shell "$?" 0
sleep 2; check restored_tab_runs_no_tmux "$(grep -c '^exec-pty:' $T/ssh.log)" "$EXECS"
kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null

# --- Control mode here: a session with two windows, one split, becomes two tabs ---
L="env TMUX_TMPDIR=$T/local-tmux tmux"
# Waits up to 20 s for the clients attached to the local session ctl to be `$1`.
ctl_clients() { for _ in $(seq 1 100); do n=$($L ls -F '#{session_name}:#{session_attached}' 2>/dev/null | sed -n 's/^ctl://p'); [ "$n" = "$1" ] && break; sleep 0.2; done; echo "$n"; }
$L new -d -s ctl -x 120 -y 40 -n one; $L split-window -h -t ctl:one; $L new-window -t ctl -n two
$L select-window -t ctl:one
mkdir -p $T/dt-tmux-cc; cp $DUSKTERM_CONFIG_DIR/config.toml $T/dt-tmux-cc/; rm -f $T/cc.txt $T/screen.txt
DUSKTERM_CONFIG_DIR=$T/dt-tmux-cc TMUX_TMPDIR=$T/local-tmux duskterm >$T/app4.log 2>&1 & APP=$!; window
TABS0=$(cat $T/tabs.txt)
palette 'tmux: Attach in control mode'
xdotool type --delay 20 'ctl'; sleep 0.3; key Return
wait_in $T/cc.txt 'two:1'; check cc_windows_are_tabs "$(paste -sd, $T/cc.txt)" "one:2,two:1"
check cc_gateway_hidden "$(cat $T/tabs.txt)" "$((TABS0 + 2))"
check cc_client_attached "$(ctl_clients 1)" 1
xdotool type --delay 20 'echo MARK-CC-$((6*7))'; key Return
wait_in $T/screen.txt 'MARK-CC-42'; check cc_typing_reaches_pane "$?" 0
for _ in $(seq 1 50); do $L capture-pane -p -t ctl:one | grep -q MARK-CC-42 && break; sleep 0.2; done
$L capture-pane -p -t ctl:one | grep -q MARK-CC-42; check cc_tmux_has_marker "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/tmux_cc_tabs.png
# A split here is a split in tmux, and comes back as a third pane.
key ctrl+shift+s
wait_in $T/cc.txt 'one:3'; check cc_split_shown "$?" 0
check cc_split_in_tmux "$($L list-panes -t ctl:one | wc -l)" 3
sleep 0.5; [ -d /out ] && import -window root /out/tmux_cc_split.png
# A window made in tmux appears as a tab; a new tab here is a new tmux window.
$L new-window -d -t ctl -n three
wait_in $T/cc.txt 'three:1'; check cc_tmux_window_is_tab "$?" 0
key ctrl+shift+t
for _ in $(seq 1 50); do [ "$($L list-windows -t ctl | wc -l)" = 4 ] && break; sleep 0.2; done
check cc_new_tab_is_window "$($L list-windows -t ctl | wc -l)" 4
for _ in $(seq 1 50); do [ "$(wc -l < $T/cc.txt)" = 4 ] && break; sleep 0.2; done
check cc_four_tabs "$(wc -l < $T/cc.txt)" 4
sleep 0.5; [ -d /out ] && import -window root /out/tmux_cc_windows.png
# Closing a tab detaches: the session and its windows stay.
key ctrl+shift+w
check cc_close_detaches "$(ctl_clients 0)" 0
for _ in $(seq 1 50); do [ ! -s $T/cc.txt ] && break; sleep 0.2; done
check cc_tabs_gone "$(cat $T/cc.txt)" ""
check cc_session_kept "$($L ls -F '#{session_name}:#{session_windows}' | grep '^ctl:')" "ctl:4"
check cc_detach_no_notice "$(cat $T/notice.txt 2>/dev/null)" ""
# Attaching again shows the same windows.
palette 'tmux: Attach in control mode'
xdotool type --delay 20 'ctl'; sleep 0.3; key Return
for _ in $(seq 1 50); do [ "$(wc -l < $T/cc.txt)" = 4 ] && break; sleep 0.2; done
check cc_reattach "$(grep -c . $T/cc.txt)" 4
# A restart attaches to the same session again: its windows come back as tabs, and no session
# is created or killed.
CC_SESSIONS=$($L ls -F '#{session_name}' | paste -sd,)
sleep 1.5; kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null
check cc_quit_leaves_session "$(ctl_clients 0)" 0
grep -c 'session = "ctl"' $T/dt-tmux-cc/session.toml > $T/cc-saved.txt; check cc_saved_once "$(cat $T/cc-saved.txt)" 1
rm -f $T/cc.txt
DUSKTERM_CONFIG_DIR=$T/dt-tmux-cc TMUX_TMPDIR=$T/local-tmux duskterm >$T/app5.log 2>&1 & APP=$!; window
for _ in $(seq 1 100); do [ "$(grep -c . $T/cc.txt 2>/dev/null)" = 4 ] && break; sleep 0.2; done
check cc_restored_tabs "$(grep -c . $T/cc.txt)" 4
check cc_restored_attached "$(ctl_clients 1)" 1
check cc_restored_same_sessions "$($L ls -F '#{session_name}' | paste -sd,)" "$CC_SESSIONS"
check cc_restored_tab_count "$(cat $T/tabs.txt)" "$((TABS0 + 4))"
sleep 0.5; [ -d /out ] && import -window root /out/tmux_cc_restored.png
# The session ending closes its tabs with a notice.
$L kill-session -t ctl
wait_in $T/notice.txt 'tmux control mode ended'; check cc_exit_notice "$?" 0
check cc_exit_closes_tabs "$(grep -c . $T/cc.txt)" 0
# A session gone while DuskTerm was closed: a notice, no tab, and tmux is not asked to make it.
key Escape
$L new -d -s ctl -n one
palette 'tmux: Attach in control mode'
xdotool type --delay 20 'ctl'; sleep 0.3; key Return
wait_in $T/cc.txt 'one:1'; check cc_attached_for_gone "$?" 0
sleep 1.5; kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null
$L kill-session -t ctl; CC_SESSIONS=$($L ls -F '#{session_name}' | paste -sd,)
rm -f $T/cc.txt $T/notice.txt
DUSKTERM_CONFIG_DIR=$T/dt-tmux-cc TMUX_TMPDIR=$T/local-tmux duskterm >$T/app6.log 2>&1 & APP=$!; window
wait_in $T/notice.txt 'could not be restored'; check cc_gone_notice "$?" 0
check cc_gone_notice_says_why "$(grep -c "can't find session" $T/notice.txt)" 1
check cc_gone_no_tabs "$(cat $T/cc.txt 2>/dev/null | grep -c .)" 0
check cc_gone_not_created "$($L ls -F '#{session_name}' 2>/dev/null | paste -sd,)" "$CC_SESSIONS"
check cc_gone_tab_count "$(cat $T/tabs.txt)" "$TABS0"
sleep 0.5; [ -d /out ] && import -window root /out/tmux_cc_gone.png
key Escape

# --- Control mode over SSH: the host's session as tabs, a dropped connection re-attaches ---
R="env TMUX_TMPDIR=$T/remote-tmux tmux"
$R split-window -t "=far x'y:"
key Escape
key ctrl+shift+e; xdotool type --delay 15 'lab'; sleep 0.3; key Return; sleep 1.5
xdotool type --delay 15 'pw'; key Return
wait_in $T/screen.txt 'ssh-ok$'; check cc_ssh_shell "$?" 0
palette 'tmux: Attach in control mode'
xdotool type --delay 20 'far'; sleep 0.3; key Return; sleep 1.5
xdotool type --delay 15 'pw'; key Return
wait_in $T/ssh.log "exec-pty:tmux -CC attach -t '=far x'\''y'"; check cc_host_command "$?" 0
wait_in $T/cc.txt ':2'; check cc_host_tabs "$(paste -sd, $T/cc.txt | sed 's/^.*:/x:/')" "x:2"
check cc_host_attached "$(clients $T/remote-tmux 1)" 1
xdotool type --delay 20 'echo MARK-CCR-$((6*7))'; key Return
wait_in $T/screen.txt 'MARK-CCR-42'; check cc_host_typing "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/tmux_cc_ssh.png
touch $T/drop; for _ in $(seq 1 50); do [ -e $T/drop ] || break; sleep 0.2; done
wait_in $T/cc.txt 'gateway'; check cc_drop_shows_gateway "$(cat $T/cc.txt)" "gateway"
key Return; sleep 1.5
xdotool type --delay 15 'pw'; key Return
for _ in $(seq 1 100); do [ "$(grep -c "^exec-pty:tmux -CC attach" $T/ssh.log)" -ge 2 ] && break; sleep 0.2; done
check cc_reconnect_runs_again "$(grep -c "^exec-pty:tmux -CC attach" $T/ssh.log)" 2
wait_in $T/cc.txt ':2'; check cc_reconnect_tabs "$(grep -c gateway $T/cc.txt)" 0
check cc_reconnect_one_session "$(lsr)" "far x'y"
[ -d /out ] && import -window root /out/tmux_cc_reconnect.png
# A restart attaches over SSH again, after the login, to the same session.
sleep 1.5; kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null
check cc_host_quit_leaves_session "$(clients $T/remote-tmux 0)" 0
grep -c "session = \"far x'y\"" $T/dt-tmux-cc/session.toml > $T/cc-saved.txt; check cc_host_saved_once "$(cat $T/cc-saved.txt)" 1
grep -c 'host = "lab"' $T/dt-tmux-cc/session.toml > $T/cc-saved.txt; check cc_host_saved_host "$(cat $T/cc-saved.txt)" 1
ATTACHES=$(grep -c "^exec-pty:tmux -CC attach" $T/ssh.log); rm -f $T/cc.txt
DUSKTERM_CONFIG_DIR=$T/dt-tmux-cc TMUX_TMPDIR=$T/local-tmux duskterm >$T/app7.log 2>&1 & APP=$!; window
# The lab tab and the control client both log in again.
for _ in 1 2 3 4 5; do grep -q ':2' $T/cc.txt 2>/dev/null && break; sleep 2; xdotool type --delay 15 'pw'; key Return; done
wait_in $T/cc.txt ':2'; check cc_host_restored_tabs "$(paste -sd, $T/cc.txt | sed 's/^.*:/x:/')" "x:2"
check cc_host_restored_command "$(grep -cF "exec-pty:tmux -CC attach -t '=far x'\''y'" $T/ssh.log)" "$((ATTACHES + 1))"
check cc_host_restored_attached "$(clients $T/remote-tmux 1)" 1
check cc_host_restored_one_session "$(lsr)" "far x'y"
key ctrl+shift+w
check cc_host_detached "$(clients $T/remote-tmux 0)" 0
check cc_host_session_kept "$(lsr)" "far x'y"
[ "$FAILED" -ne 0 ] && { echo "--- cc.txt"; cat $T/cc.txt; tail -20 $T/app4.log; }
kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null

# --- No tmux on PATH: the notice, and no tab (a fresh config, so no SSH tab is restored) ---
mkdir -p $T/no-tmux $T/dt-tmux-2; rm -f $T/notice.txt
cp $DUSKTERM_CONFIG_DIR/config.toml $T/dt-tmux-2/
DUSKTERM_CONFIG_DIR=$T/dt-tmux-2 PATH=$T/no-tmux /usr/local/bin/duskterm >$T/app3.log 2>&1 & APP=$!; window
TABS=$(cat $T/tabs.txt)
palette 'tmux: New session'
wait_in $T/notice.txt 'tmux is not installed'; check not_installed_notice "$?" 0
check no_tab_without_tmux "$(cat $T/tabs.txt)" "$TABS"
[ "$FAILED" -ne 0 ] && { tail -5 $T/app.log; tail -5 $T/app2.log; tail -5 $T/app3.log; tail -20 $T/ssh.log; tail -20 $T/screen.txt; }
kill "$APP" "$SRV" 2>/dev/null; wait "$APP" "$SRV" 2>/dev/null
TMUX_TMPDIR=$T/local-tmux tmux kill-server 2>/dev/null; TMUX_TMPDIR=$T/remote-tmux tmux kill-server 2>/dev/null
exit $FAILED
