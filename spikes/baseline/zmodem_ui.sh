#!/bin/bash
# ZMODEM in a local pane with real X11 input and lrzsz: receive, send, cancel. Needs the
# duskterm-smoke image (lrzsz is installed when missing).
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=/tmp/run
export DT_PROBE_WINDOW=900x600 DUSKTERM_CONFIG_DIR=/tmp/dt-zm DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_PICK=/tmp/pick
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR" /tmp/t /tmp/pick/up /tmp/remote /tmp/recv; chmod 700 "$XDG_RUNTIME_DIR"
command -v lrzsz-sz >/dev/null || pacman -Sy --noconfirm lrzsz >/dev/null 2>&1
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.5; }
run() { xdotool type --delay 15 "$1"; xdotool key Return; sleep 0.4; }
hash() { sha256sum < "$1" | cut -d' ' -f1; }
wait_file() { for _ in $(seq 1 "${3:-100}"); do [ -f "$1" ] && [ "$(stat -c %s "$1")" = "$2" ] && return; sleep 0.1; done; }
head -c 20000000 /dev/urandom > /tmp/remote/out.bin
printf 'ctrl \x18\x11\x13 bytes\r\n' > /tmp/pick/up/a.txt; head -c 3000000 /dev/urandom > /tmp/pick/up/b.bin
head -c 500000000 /dev/zero > /tmp/remote/big.bin
duskterm >/tmp/app.log 2>&1 & APP=$!; window

# --- remote sz: DuskTerm receives ---
START=$(date +%s%N)
run 'cd /tmp/remote && lrzsz-sz out.bin'
wait_file /tmp/pick/out.bin 20000000 300
END=$(date +%s%N)
check sz_file_received "$(hash /tmp/pick/out.bin 2>/dev/null)" "$(hash /tmp/remote/out.bin)"
echo "receive: 20 MB in $(( (END - START) / 1000000 )) ms"
sleep 0.5; run 'echo after-sz > /tmp/t/after1'
check shell_usable_after_sz "$(cat /tmp/t/after1 2>/dev/null)" after-sz

# --- remote rz: DuskTerm sends the picked files ---
run 'cd /tmp/recv && lrzsz-rz'
wait_file /tmp/recv/b.bin 3000000 300
check rz_text_file "$(hash /tmp/recv/a.txt 2>/dev/null)" "$(hash /tmp/pick/up/a.txt)"
check rz_binary_file "$(hash /tmp/recv/b.bin 2>/dev/null)" "$(hash /tmp/pick/up/b.bin)"
sleep 0.5; run 'echo after-rz > /tmp/t/after2'
check shell_usable_after_rz "$(cat /tmp/t/after2 2>/dev/null)" after-rz

# --- Ctrl+C cancels a running transfer ---
rm -f /tmp/pick/big.bin
run 'cd /tmp/remote && lrzsz-sz big.bin'
sleep 1.5; key ctrl+c; sleep 2
[ "$(stat -c %s /tmp/pick/big.bin 2>/dev/null || echo 0)" -lt 500000000 ]; check cancel_stops_early "$?" 0
check sz_ended_after_cancel "$(pgrep -c lrzsz-sz)" 0
key Return; run 'echo after-cancel > /tmp/t/after3'
check shell_usable_after_cancel "$(cat /tmp/t/after3 2>/dev/null)" after-cancel
kill -0 "$APP" 2>/dev/null; check app_alive "$?" 0
kill "$APP" 2>/dev/null
exit $FAILED
