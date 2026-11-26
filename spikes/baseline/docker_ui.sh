#!/bin/bash
# Containers module with real X11 input. No runtime is in the smoke image: fake CLIs stand in.
# Here: a `docker` and a `podman` that each list one container and log the exec they receive
# before starting a shell, and a `virsh` whose list fails (its error is a row). On an SSH host
# (the test server, PATH with only its own fakes): a `pct` that lists containers and logs
# `enter`, and a `qm` that answers "permission denied". Waits poll the screen dump, the rows
# dump and the server log.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-docker DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_TABS=$T/tabs.txt DUSKTERM_TEST_SCREEN=$T/screen.txt DUSKTERM_TEST_DUMP=$T/dump.txt
export DUSKTERM_TEST_NOTICE=$T/notice.txt DUSKTERM_TEST_CONTAINERS=$T/rows.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR" $T/bin $T/remote-bin; chmod 700 "$XDG_RUNTIME_DIR"
fake() { cat > "$1"; chmod +x "$1"; }
fake $T/bin/docker <<'SH'
#!/bin/sh
case "$1" in
  ps) printf 'a1b2c3\tweb-app\tnginx:1.27\n' ;;
  exec) echo "$@" >> /tmp/docker-exec.log; PS1='docker-ok$ ' exec sh ;;
esac
SH
fake $T/bin/podman <<'SH'
#!/bin/sh
case "$1" in
  ps) printf '4f1c2a9b\tpodman-db\tpostgres:16\n' ;;
  exec) echo "$@" >> /tmp/podman-exec.log; PS1='podman-ok$ ' exec sh ;;
esac
SH
fake $T/bin/virsh <<'SH'
#!/bin/sh
echo 'error: failed to connect to the hypervisor' >&2; exit 1
SH
fake $T/remote-bin/pct <<'SH'
#!/bin/sh
case "$1" in
  list) printf 'VMID       Status     Lock         Name\n101        running                 ct-web\n102        stopped                 ct-old\n' ;;
  enter) echo "$@" >> /tmp/pct.log; PS1='pct-ok$ ' exec sh ;;
esac
SH
fake $T/remote-bin/qm <<'SH'
#!/bin/sh
echo 'ipcc_send_rec[1] failed: Permission denied' >&2; exit 2
SH
export PATH=$T/bin:$PATH
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.5; }
palette() { key ctrl+shift+p; xdotool type --delay 20 "$1"; sleep 0.4; key Return; sleep 0.8; }
# Waits up to 20 s for `file` to hold `pattern`; 0 when it does.
wait_in() { for _ in $(seq 1 100); do grep -qF -- "$2" "$1" 2>/dev/null && return 0; sleep 0.2; done; return 1; }
printf 'version = 1\n[ssh]\nverify_host_keys = false\n[terminal]\ncursor_blink = false\n[modules]\ndocker = true\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2242\nuser = "dusk"\n' > $DUSKTERM_CONFIG_DIR/config.toml
PATH=$T/remote-bin:/usr/bin:/bin /usr/local/bin/test_server 2242 $T/ssh.log $T/hostkey & SRV=$!; sleep 0.5
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 1

# --- Here: both containers listed, the failing runtime as a row; open each ---
palette 'Containers: Open'
wait_in $T/rows.txt 'web-app|Docker · nginx:1.27 · Local'; check docker_listed "$?" 0
wait_in $T/rows.txt 'podman-db|Podman · postgres:16 · Local'; check podman_listed "$?" 0
wait_in $T/rows.txt 'libvirt: error: failed to connect to the hypervisor|Local'; check failed_runtime_is_a_row "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/containers-pick.png
xdotool type --delay 20 'web-app'; sleep 0.3; key Return; sleep 1.5
check container_tab_opened "$(cat $T/tabs.txt 2>/dev/null)" 2
check exec_into_container "$(cut -d' ' -f1-3 /tmp/docker-exec.log 2>/dev/null)" "exec -it a1b2c3"
wait_in $T/screen.txt 'docker-ok$'; check docker_prompt "$?" 0
palette 'Containers: Open'
xdotool type --delay 20 'podman-db'; sleep 0.3; key Return; sleep 1.5
check podman_tab_opened "$(cat $T/tabs.txt 2>/dev/null)" 3
check exec_into_podman "$(cut -d' ' -f1-3 /tmp/podman-exec.log 2>/dev/null)" "exec -it 4f1c2a9b"
wait_in $T/screen.txt 'podman-ok$'; check podman_prompt "$?" 0
xdotool type --delay 20 'echo MARK-$((6*7))'; key Return
wait_in $T/screen.txt 'MARK-42'; check podman_shell_runs "$?" 0

# --- The profile selector lists this machine's guests ---
key ctrl+shift+e; xdotool type --delay 20 'Podman: podman-db'; sleep 0.8
wait_in $T/dump.txt 'Containers|Podman: podman-db'; check selector_lists_guest "$?" 0
key Return; sleep 1.5
check selector_opens_guest "$(wc -l < /tmp/podman-exec.log)" 2
check selector_tab_opened "$(cat $T/tabs.txt 2>/dev/null)" 4

# --- Over SSH: the host's runtimes in one exec, pct's guest opened in an SSH tab ---
key ctrl+shift+e; xdotool type --delay 15 'lab'; sleep 0.3; key Return; sleep 1.5
xdotool type --delay 15 'pw'; key Return
wait_in $T/screen.txt 'ssh-ok$'; check ssh_shell "$?" 0
rm -f $T/rows.txt
palette 'Containers: Open'
wait_in $T/rows.txt 'ct-web|Proxmox CT · 101 · dusk@127.0.0.1'; check host_guest_listed "$?" 0
wait_in $T/rows.txt 'Proxmox VM: ipcc_send_rec[1] failed: Permission denied|dusk@127.0.0.1'; check host_error_is_a_row "$?" 0
check host_stopped_not_listed "$(grep -c 'ct-old' $T/rows.txt)" 0
check local_still_listed "$(grep -c 'web-app|' $T/rows.txt)" 1
check one_host_exec "$(grep -c "^exec:exec sh -c 'if command -v docker" $T/ssh.log)" 1
sleep 0.5; [ -d /out ] && import -window root /out/containers-ssh-pick.png
xdotool type --delay 20 'ct-web'; sleep 0.3; key Return; sleep 1.5
xdotool type --delay 15 'pw'; key Return
wait_in $T/ssh.log 'exec-pty:pct enter 101'; check host_command_line "$?" 0
wait_in /tmp/pct.log 'enter 101'; check pct_received "$(cat /tmp/pct.log 2>/dev/null)" "enter 101"
wait_in $T/screen.txt 'pct-ok$'; check pct_prompt "$?" 0
sleep 0.5; [ -d /out ] && import -window root /out/containers-pct.png
kill $APP 2>/dev/null; sleep 0.5

# --- No runtime anywhere: the notice ---
rm -f $T/notice.txt
mkdir -p $T/dt-docker2; printf 'version = 1\n[modules]\ndocker = true\n' > $T/dt-docker2/config.toml
PATH=/usr/bin:/bin DUSKTERM_CONFIG_DIR=$T/dt-docker2 /usr/local/bin/duskterm >$T/app2.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 1
palette 'Containers: Open'
wait_in $T/notice.txt 'No container runtime found'; check no_runtime_notice "$(cat $T/notice.txt 2>/dev/null)" "No container runtime found"

[ "$FAILED" -ne 0 ] && { tail -5 $T/app.log; tail -5 $T/app2.log; tail -20 $T/ssh.log; tail -20 $T/screen.txt; cat $T/rows.txt; }
kill $APP $SRV 2>/dev/null
exit $FAILED
