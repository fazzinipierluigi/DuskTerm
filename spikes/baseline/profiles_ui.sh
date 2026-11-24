#!/bin/bash
# Profiles from the settings page with real X11 input: create an SSH profile, connect, duplicate, delete.
# Needs the duskterm-smoke image, the ssh test server, and --cap-add=IPC_LOCK.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=900x600 DUSKTERM_CONFIG_DIR=$T/dt-prof DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_DUMP=$T/dump.txt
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
type_text() { xdotool type --delay 20 "$1"; sleep 0.3; }
profiles_page() { key ctrl+comma; for _ in 1 2 3 4; do key Tab; done; }
profiles() { grep -c '^\[\[profiles\]\]' "$CONFIG" 2>/dev/null; }
printf 'version = 1\n' > "$CONFIG"
test_server 2222 $T/ssh.log $T/hostkey & SRV=$!; sleep 0.5
duskterm >$T/app.log 2>&1 & APP=$!; window

# --- create ---
profiles_page; key Return
type_text 'lab server'; key Tab; key Tab
type_text '127.0.0.1'; key Tab; type_text '2222'; key Tab; type_text 'dusk'; key Return; sleep 0.5
check new_profile_saved "$(profiles)" 1
grep -q 'host = "127.0.0.1"' "$CONFIG"; check host_saved "$?" 0
grep -q 'port = 2222' "$CONFIG"; check port_saved "$?" 0
grep -q 'user = "dusk"' "$CONFIG"; check user_saved "$?" 0
grep -q 'name = "lab server"' "$CONFIG"; check name_saved "$?" 0
# --- validation: an empty form is not saved; Escape closes the editor ---
key Up; key Return; key Return; sleep 0.3
check empty_form_not_saved "$(profiles)" 1
key Escape; key Escape

# --- connect from the profile selector ---
key ctrl+shift+e; type_text 'lab'; key Return; sleep 0.8
key Down; key Return
type_text 'pw'; key Return; sleep 1.2
check created_profile_connects "$(grep -c '^auth' $T/ssh.log)" 1
check tab_named_after_profile "$(xdotool getwindowname "$W")" "lab server"
grep -rqs 'pw' "$CONFIG"; check password_not_in_config "$?" 1

# --- selector: recent first, quick connect, manage profiles ---
key ctrl+shift+e; sleep 0.3
check recent_profile_listed_first "$(head -1 $T/dump.txt)" "Recent|lab server"
type_text 'dusk@127.0.0.1:2222'; key Return; sleep 0.8
type_text 'pw'; key Return; sleep 1.2
check quick_connect_opens_ssh "$(grep -c '^auth' $T/ssh.log)" 2
key ctrl+shift+e; type_text 'manage'; key Return; sleep 0.5
check manage_profiles_opens_settings "$(xdotool getwindowname "$W")" Settings
key Escape

# --- edit, delete with confirmation ---
profiles_page; key Down; key Return
key BackSpace; key BackSpace; key BackSpace; key BackSpace; key BackSpace; key BackSpace
type_text 'box'; key Return; sleep 0.5
grep -q 'name = "lab box"' "$CONFIG"; check edit_renames "$?" 0
check edit_keeps_one_profile "$(profiles)" 1
key Delete; sleep 0.3
check first_delete_only_asks "$(profiles)" 1
key Delete; sleep 0.5
check second_delete_removes "$(profiles)" 0
key Escape

kill "$APP" "$SRV" 2>/dev/null
exit $FAILED
