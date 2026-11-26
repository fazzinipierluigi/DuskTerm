#!/bin/bash
# Config sync with real X11 input against the local fake_gist server (no network): a conflict
# shows the diff dialog, "Use remote" applies the remote side, and the Config sync page restores
# the snapshot taken before the download. Needs the fake_gist example and gnome-keyring
# (run the container with --cap-add=IPC_LOCK).
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-sync DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_SYNC_DUMP=$T/sync.txt DUSKTERM_TEST_DUMP=$T/dump.txt DUSKTERM_TEST_GIST_API=http://127.0.0.1:8098
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
eval "$(dbus-daemon --session --fork --print-address=1 | sed 's/^/export DBUS_SESSION_BUS_ADDRESS=/')"
eval "$(echo -n test | gnome-keyring-daemon --unlock --components=secrets)"
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.5; }
wait_for() { for _ in $(seq 1 150); do grep -q -- "$1" $T/sync.txt 2>/dev/null && return 0; sleep 0.2; done; return 1; }
selected() { for _ in 1 2 3 4 5; do v=$(sed -n 's/^selected=//p' $T/dump.txt); [ -n "$v" ] && break; sleep 0.2; done; echo "$v"; }
row() { sed -n 's/^row=//p' $T/dump.txt; }
goto_section() {
  for _ in $(seq 1 30); do
    local before; before=$(selected)
    [ "$before" = "$1" ] && break
    xdotool key --clearmodifiers Tab
    for _ in $(seq 1 100); do now=$(selected); [ -n "$now" ] && [ "$now" != "$before" ] && break; sleep 0.05; done
  done
  sleep 0.3
}
move_to() {
  for _ in $(seq 1 30); do
    local before; before=$(row)
    [ "$before" = "$2" ] && return
    xdotool key --clearmodifiers "$1"
    for _ in $(seq 1 100); do now=$(row); [ -n "$now" ] && [ "$now" != "$before" ] && break; sleep 0.05; done
  done
}
fake_gist serve 8098 & SRV=$!; sleep 0.3

# 1. The token and the passphrase go to the keychain from the Config sync page; "Sync now"
# creates the Gist.
printf 'version = 1\n[terminal]\nfont_size = 13.0\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!; window
key ctrl+comma; sleep 0.3
goto_section "Config sync"
move_to Down "Secret sync token"; key Return; xdotool type --delay 15 'ghp_flow'; key Return
move_to Down "Sync passphrase"; key Return; xdotool type --delay 15 'flow passphrase'; key Return
check token_in_keychain "$(secret-tool lookup url secret://sync:github-token)" ghp_flow
move_to Down "Sync now"; key Return
wait_for 'Settings uploaded.'; check first_sync_uploads "$?" 0
for _ in $(seq 1 50); do grep -q 'gist_id = "abc123"' "$CONFIG" && break; sleep 0.2; done
check first_sync_creates_gist "$(grep -c 'gist_id = "abc123"' "$CONFIG")" 1
kill "$APP"; sleep 1
# From now on "Sync automatically" syncs at every start.
sed -i '/^gist_id = "abc123"/a auto = true' "$CONFIG"

# 2. Another device changes the same setting; then this one changes it too.
printf 'version = 1\n[terminal]\nfont_size = 16.0\n' > $T/other.toml
fake_gist device http://127.0.0.1:8098 abc123 'flow passphrase' $T/other-state $T/other.toml > $T/other.txt 2>&1
check other_device_pushes "$(grep -c 'Pushed\|Merged' $T/other.txt)" 1
sed -i 's/font_size = 13.0/font_size = 14.0/' "$CONFIG"
rm -f $T/sync.txt

# 3. The next sync finds the conflict and shows the diff.
duskterm >$T/app.log 2>&1 & APP=$!; window
wait_for '^\[settings\]'; check conflict_dialog_shown "$?" 0
check dialog_lists_local_key "$(grep -c '^- font_size = 14.0$' $T/sync.txt)" 1
check dialog_lists_remote_key "$(grep -c '^+ font_size = 16.0$' $T/sync.txt)" 1
check dialog_hides_module_settings "$(grep -c 'gist_id\|auto = true' $T/sync.txt)" 0
[ -d /out ] && import -window root /out/sync-conflict.png
check conflict_changes_nothing "$(grep -c 'font_size = 14.0' "$CONFIG")" 1
# Cancel is highlighted: one step left is "Use remote".
key Left; key Return
wait_for 'Settings downloaded and applied.'; check use_remote_applies "$?" 0
for _ in $(seq 1 50); do grep -q 'font_size = 16.0' "$CONFIG" && break; sleep 0.2; done
check config_has_remote_value "$(grep -c 'font_size = 16.0' "$CONFIG")" 1
key Escape; sleep 0.3

# 4. The Config sync page restores the snapshot taken before the download.
key ctrl+comma; sleep 0.3
goto_section "Config sync"; check reached_config_sync "$(selected)" "Config sync"
move_to Down "Restore a snapshot"; check reached_restore_row "$(row)" "Restore a snapshot"
key Return; sleep 0.5
[ -d /out ] && import -window root /out/sync-snapshots.png
key Return; sleep 0.5
[ -d /out ] && import -window root /out/sync-restore-confirm.png
check restore_asks_first "$(grep -c 'font_size = 16.0' "$CONFIG")" 1
key Left; key Return
wait_for 'Snapshot restored.'; check snapshot_restored "$?" 0
for _ in $(seq 1 50); do grep -q 'font_size = 14.0' "$CONFIG" && break; sleep 0.2; done
check restore_brings_back_old_value "$(grep -c 'font_size = 14.0' "$CONFIG")" 1
check restore_keeps_gist "$(grep -c 'gist_id = "abc123"' "$CONFIG")" 1
# 5. The replaced settings became the newest snapshot: restoring it undoes the restore.
key Escape; rm -f $T/sync.txt
move_to Down "Restore a snapshot"; key Return; sleep 0.5; key Return; sleep 0.5; key Left; key Return
wait_for 'Snapshot restored.'; check undo_restored "$?" 0
for _ in $(seq 1 50); do grep -q 'font_size = 16.0' "$CONFIG" && break; sleep 0.2; done
check undo_brings_back_replaced_value "$(grep -c 'font_size = 16.0' "$CONFIG")" 1

[ "$FAILED" -ne 0 ] && { cat $T/sync.txt; cat $T/other.txt; tail -20 $T/app.log; cat "$CONFIG"; }
kill "$APP" "$SRV" 2>/dev/null
exit $FAILED
