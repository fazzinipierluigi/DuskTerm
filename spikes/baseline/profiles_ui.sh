#!/bin/bash
# Profiles from the settings page with real X11 input: create an SSH profile, connect, duplicate, delete.
# Needs the duskterm-smoke image, the ssh test server, and --cap-add=IPC_LOCK.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=900x600 DUSKTERM_CONFIG_DIR=$T/dt-prof DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_DUMP=$T/dump.txt DUSKTERM_TEST_TABS=$T/tabs.txt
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
profiles_page() { key ctrl+comma; for _ in 1 2; do key Tab; done; }
profiles() { grep -c '^\[\[profiles\]\]' "$CONFIG" 2>/dev/null; }
row() { sed -n 's/^row=//p' $T/dump.txt; }
goto_row() { for _ in $(seq 1 40); do [ "$(row)" = "$1" ] && return; key Down; done; }
count() { grep -c "$1" "$CONFIG"; }
focus() { sed -n 's/^editor_focus=//p' $T/dump.txt; }
editor_to() { for _ in $(seq 1 60); do [ "$(focus)" = "$1" ] && return; xdotool key --clearmodifiers Tab; sleep 0.15; done; }
# New, New profile, then the base profile chosen in Tabby's selector.
new_from() { goto_row New; key Return; key Return; sleep 0.3; type_text "$1"; key Return; sleep 0.5; }
printf 'version = 1\n' > "$CONFIG"
test_server 2222 $T/ssh.log $T/hostkey & SRV=$!; sleep 0.5
duskterm >$T/app.log 2>&1 & APP=$!; window

# --- create ---
profiles_page; new_from 'SSH connection'
type_text 'lab server'; editor_to Host
type_text '127.0.0.1'; editor_to Port; type_text '2222'; editor_to User; type_text 'dusk'; key Return; sleep 0.5
check new_profile_saved "$(profiles)" 1
grep -q 'host = "127.0.0.1"' "$CONFIG"; check host_saved "$?" 0
grep -q 'port = 2222' "$CONFIG"; check port_saved "$?" 0
grep -q 'user = "dusk"' "$CONFIG"; check user_saved "$?" 0
grep -q 'name = "lab server"' "$CONFIG"; check name_saved "$?" 0
# --- validation: a form without a host is not saved; Escape closes the editor ---
new_from 'SSH connection'; key Return; sleep 0.3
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
profiles_page; goto_row 'profile:lab server'; key Return
key BackSpace; key BackSpace; key BackSpace; key BackSpace; key BackSpace; key BackSpace
type_text 'box'; key Return; sleep 0.5
grep -q 'name = "lab box"' "$CONFIG"; check edit_renames "$?" 0
check edit_keeps_one_profile "$(profiles)" 1
key Delete; sleep 0.3; key Return; sleep 0.3
check first_delete_only_asks "$(profiles)" 1
key Delete; key Left; key Return; sleep 0.5
check second_delete_removes "$(profiles)" 0
key Escape

# --- Tabby's profiles page ---
profiles_page; new_from 'SSH connection'
editor_to Host; type_text '127.0.0.1'; editor_to Port; type_text '2222'; editor_to User; type_text 'dusk'; key Return; sleep 0.5
grep -q 'name = "dusk@127.0.0.1:2222"' "$CONFIG"; check new_profile_from_template "$?" 0
goto_row 'profile:dusk@127.0.0.1:2222'; key Right; key Return; sleep 0.3; key Return; sleep 0.5
grep -q 'name = "dusk@127.0.0.1:2222 copy"' "$CONFIG"; check duplicate_names_copy "$?" 0
goto_row 'profile:dusk@127.0.0.1:2222 copy'; key Right; key Down; key Return; sleep 0.5
key Escape; key ctrl+shift+e; sleep 0.3
check hide_removes_from_selector "$(grep -c 'copy' $T/dump.txt)" 0
key Escape
profiles_page; goto_row 'profile:dusk@127.0.0.1:2222 copy'; key Delete; key Return; sleep 0.3
check delete_keep_is_default "$(count '^\[\[profiles\]\]')" 2
key Delete; key Left; key Return; sleep 0.5
check delete_asks_delete_or_keep "$(count '^\[\[profiles\]\]')" 1
goto_row New; key Return; key Down; key Return; sleep 0.3; type_text 'Servers'; key Return; sleep 0.3
goto_row New; key Return; key Down; key Return; sleep 0.3; type_text 'Web'; key Tab; key Down; key Return; sleep 0.5
SERVERS=$(grep -B1 'name = "Servers"' "$CONFIG" | sed -n 's/^id = "\(.*\)"/\1/p')
grep -A3 'name = "Web"' "$CONFIG" | grep -q "parent = \"$SERVERS\""; check group_editor_sets_parent "$?" 0
# Group and Icon are dropdowns with search, as Tabby: any group can be picked, not only the first.
goto_row 'profile:dusk@127.0.0.1:2222'; key Return; sleep 0.3; editor_to Group; key Return; sleep 0.5
type_text 'Web'; key Return; sleep 0.3
editor_to Icon; key Return; sleep 0.5; type_text 'docker'; key Return; sleep 0.3
editor_to Save; key Return; sleep 0.5
WEB=$(grep -B1 'name = "Web"' "$CONFIG" | sed -n 's/^id = "\(.*\)"/\1/p')
check group_dropdown_picks_any_group "$(count "^group = \"$WEB\"")" 1
check icon_dropdown_saves_tabby_name "$(count '^icon = "fab fa-docker"')" 1
goto_row 'group:Web'; key Delete; key Left; key Return; sleep 0.3; key Return; sleep 0.5
check group_delete_moves_profiles "$(count '^group = ')" 0
check group_delete_keeps_profiles "$(count '^\[\[profiles\]\]')" 1
# A name typed in the Group dropdown creates the group.
goto_row 'profile:dusk@127.0.0.1:2222'; key Return; sleep 0.3; editor_to Group; key Return; sleep 0.5
type_text 'Lab'; key Return; sleep 0.3; editor_to Save; key Return; sleep 0.5
LAB=$(grep -B1 'name = "Lab"' "$CONFIG" | sed -n 's/^id = "\(.*\)"/\1/p')
[ -n "$LAB" ] && [ "$(count "^group = \"$LAB\"")" = 1 ]; check typed_group_is_created "$?" 0
goto_row 'Default profile for new tabs'; key Return; key Return; sleep 0.5
grep -q '^default_profile = ' "$CONFIG"; check default_profile_saved "$?" 0
key Escape; key ctrl+shift+t; sleep 1; type_text 'pw'; key Return; sleep 1.2
check default_profile_opens_on_new_tab "$(grep -c '^auth' $T/ssh.log)" 3

# --- Tabby's editor: saved password, session end, dynamic title ---
SECRET_URL=ssh://dusk@127.0.0.1:2222
profiles_page; goto_row 'profile:dusk@127.0.0.1:2222'; key Return; sleep 0.3
editor_to 'Set password'; key Return; sleep 0.3; type_text 'pw'; key Return; sleep 0.5
check password_saved_in_keychain "$(secret-tool lookup url $SECRET_URL)" pw
editor_to 'When a session ends'; key Right; key Right; key Right
editor_to 'Disable dynamic tab title'; key space
editor_to 'Save'; key Return; sleep 0.5
grep -q 'behavior_on_session_end = "close"' "$CONFIG"; check session_end_saved "$?" 0
grep -q 'disable_dynamic_title = true' "$CONFIG"; check dynamic_title_saved "$?" 0
key Escape
key ctrl+shift+e; type_text 'dusk@127'; key Return; sleep 1.5
check ssh_set_password_then_connects_without_prompt "$(grep -c '^auth' $T/ssh.log)" 4
# The test server echoes input: an OSC title typed here comes back as output.
key Escape; type_text ']0;remote-title'; key ctrl+g; sleep 0.5
check disable_dynamic_title_keeps_name "$(xdotool getwindowname "$W")" "dusk@127.0.0.1:2222"
BEFORE=$(cat $T/tabs.txt)
kill "$SRV"; sleep 2
# Both tabs of the profile close: the one just opened and the default profile's tab.
check session_end_close_closes_tab "$(cat $T/tabs.txt)" "$((BEFORE - 2))"
profiles_page; goto_row 'profile:dusk@127.0.0.1:2222'; key Return; sleep 0.3
editor_to 'Forget'; key Return; sleep 0.3; editor_to 'Save'; key Return; sleep 0.5
check forget_removes_saved_password "$(secret-tool lookup url $SECRET_URL)" ""

kill "$APP" "$SRV" 2>/dev/null
exit $FAILED
