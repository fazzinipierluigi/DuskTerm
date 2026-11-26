#!/bin/bash
# SSH profile flow with real X11 input. Needs a binary built with the `ssh` feature and the test server.
# Run the container with --cap-add=IPC_LOCK so gnome-keyring can start as the test keychain.
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=/tmp/run
export DT_PROBE_WINDOW=900x600 DUSKTERM_CONFIG_DIR=/tmp/dt-ssh DUSKTERM_NO_SHELL_INTEGRATION=1
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
# A session bus and an unlocked keychain, as on a desktop.
eval "$(dbus-daemon --session --fork --print-address=1 | sed 's/^/export DBUS_SESSION_BUS_ADDRESS=/')"
eval "$(echo -n test | gnome-keyring-daemon --unlock --components=secrets)"
SECRET_URL=ssh://dusk@127.0.0.1:2222
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.6; }
open_profile() { key ctrl+shift+e; xdotool type --delay 15 'lab'; sleep 0.3; key Return; sleep 0.8; }
printf 'version = 1\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2222\nuser = "dusk"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
test_server 2222 /tmp/ssh1.log /tmp/hostkey & SRV=$!; sleep 0.5
duskterm >/tmp/app.log 2>&1 & APP=$!; window
open_profile
check unknown_key_sends_no_credentials "$(grep -c '^auth' /tmp/ssh1.log)" 0
key Escape; sleep 0.3
[ -e "$DUSKTERM_CONFIG_DIR/known_hosts" ]; check cancel_does_not_trust "$?" 1
open_profile
key Return; sleep 0.3
[ -e "$DUSKTERM_CONFIG_DIR/known_hosts" ]; check enter_alone_does_not_trust "$?" 1
open_profile
key Down; key Return
xdotool type --delay 15 'pw'; sleep 0.2; key Return; sleep 1
grep -q ' SHA256:' "$DUSKTERM_CONFIG_DIR/known_hosts"; check key_trusted "$?" 0
check password_authenticates "$(grep -c '^auth' /tmp/ssh1.log)" 1
xdotool type --delay 15 'hello'; sleep 0.5
grep -q '^data:o' /tmp/ssh1.log; check input_reaches_server "$?" 0
# Whole words only: the random host key fingerprint can contain the letters "pw".
grep -rqsw 'pw' "$DUSKTERM_CONFIG_DIR/config.toml" "$DUSKTERM_CONFIG_DIR/known_hosts"; check password_not_stored "$?" 1
# --- restore and reconnect, as Tabby ---
sleep 1; kill "$APP"; sleep 0.8
duskterm >/tmp/app.log 2>&1 & APP=$!; window; sleep 1.5
check password_not_remembered_by_default "$(secret-tool lookup url "$SECRET_URL")" ""
# The key is known, so only the password is asked for the restored SSH tab. Tab ticks Remember.
xdotool type --delay 15 'pw'; sleep 0.2; key Tab; key Return; sleep 1.5
check restore_reconnects_ssh "$(grep -c '^auth' /tmp/ssh1.log)" 2
check restore_opens_no_extra_shell "$(pgrep -P "$APP" -c bash)" 1
check remembered_password_in_keychain "$(secret-tool lookup url "$SECRET_URL")" pw
grep -rqsw 'pw' "$DUSKTERM_CONFIG_DIR"; check remembered_password_not_in_files "$?" 1
kill "$SRV"; sleep 1
test_server 2222 /tmp/ssh1.log /tmp/hostkey & SRV=$!; sleep 0.5
# Any key reconnects, and the saved password logs in without a prompt.
key space; sleep 1.5
check key_press_reconnects "$(grep -c '^auth' /tmp/ssh1.log)" 3
xdotool type --delay 15 'zq'; sleep 0.5
grep -q '^data:z' /tmp/ssh1.log; check saved_password_skips_prompt "$?" 0
# Auto sudo password: Enter pastes the saved password, any other key passes through.
xdotool type --delay 15 'sudo'; key Return; sleep 1
key Return; sleep 0.8
grep -q '^data:pw\\n$' /tmp/ssh1.log; check sudo_enter_pastes_password "$?" 0
xdotool type --delay 15 'sudo'; key Return; sleep 1
xdotool type --delay 15 'k'; sleep 0.6
check sudo_other_key_passes "$(grep -c '^data:pw' /tmp/ssh1.log)" 1
grep -q '^data:k$' /tmp/ssh1.log; check sudo_other_key_reaches_server "$?" 0
# A saved password the server rejects is deleted and asked again in the same tab.
echo -n wrong | secret-tool store --label=DuskTerm url "$SECRET_URL" username dusk
kill "$SRV"; sleep 1
test_server 2222 /tmp/ssh1.log /tmp/hostkey & SRV=$!; sleep 0.5
key space; sleep 2
xdotool type --delay 15 'pw'; sleep 0.2; key Return; sleep 1.5
check rejected_password_asks_again "$(grep -c '^auth' /tmp/ssh1.log)" 5
check rejected_password_deleted "$(secret-tool lookup url "$SECRET_URL")" ""
kill "$SRV"; sleep 0.5
test_server 2222 /tmp/ssh2.log & SRV=$!; sleep 0.5
key ctrl+shift+t
open_profile
key Return; sleep 0.5
xdotool type --delay 15 'pw'; key Return; sleep 0.8
check changed_key_sends_no_credentials "$(grep -c '^auth' /tmp/ssh2.log)" 0
kill "$APP" "$SRV" 2>/dev/null; sleep 0.5
# A disabled module offers nothing: Enter reaches the server as is.
printf 'version = 1\n[modules]\nauto-sudo-password = false\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2222\nuser = "dusk"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
rm -f "$DUSKTERM_CONFIG_DIR/session.toml"
echo -n pw | secret-tool store --label=DuskTerm url "$SECRET_URL" username dusk
test_server 2222 /tmp/ssh3.log /tmp/hostkey & SRV=$!; sleep 0.5
duskterm >/tmp/app.log 2>&1 & APP=$!; window
open_profile; sleep 1
xdotool type --delay 15 'sudo'; key Return; sleep 1
key Return; sleep 0.8
check disabled_module_sends_no_password "$(grep -c '^data:pw' /tmp/ssh3.log)" 0
kill "$APP" "$SRV" 2>/dev/null; sleep 0.5

# --- vault, as Tabby: secrets go to the vault once it is set up ---
VAULT=$DUSKTERM_CONFIG_DIR/vault.bin
vault_page() { key ctrl+comma; for _ in 1 2 3 4 5 6 7 8 9; do xdotool key Tab; sleep 0.05; done; sleep 0.3; }
auths() { grep -c '^auth' /tmp/ssh4.log; }
printf 'version = 1\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2222\nuser = "dusk"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
rm -f "$DUSKTERM_CONFIG_DIR/session.toml" "$VAULT"; secret-tool clear url "$SECRET_URL"
test_server 2222 /tmp/ssh4.log /tmp/hostkey & SRV=$!; sleep 0.5
duskterm >/tmp/app.log 2>&1 & APP=$!; window
vault_page; key Return
xdotool type --delay 15 'master'; key Return; sleep 3
[ -s "$VAULT" ]; check vault_set_up_from_settings "$?" 0
key Escape
open_profile; sleep 0.5
xdotool type --delay 15 'pw'; sleep 0.2; key Tab; key Return; sleep 1.5
check vault_login "$(auths)" 1
check vault_keeps_password_out_of_keychain "$(secret-tool lookup url "$SECRET_URL")" ""
grep -qs 'pw' "$VAULT"; check vault_file_is_encrypted "$?" 1
xdotool type --delay 15 'sudo'; key Return; sleep 1
key Return; sleep 0.8
grep -q '^data:pw\\n$' /tmp/ssh4.log; check vault_sudo_pastes_password "$?" 0
sleep 1; kill "$APP"; sleep 0.8
# A wrong passphrase leaves the vault locked and falls back to the password prompt.
duskterm >/tmp/app.log 2>&1 & APP=$!; window; sleep 1.5
xdotool type --delay 15 'nope'; key Return; sleep 3
key Escape; sleep 0.5
check wrong_passphrase_sends_nothing "$(auths)" 1
kill "$APP"; sleep 0.8
# The restored SSH tab asks to unlock the vault, then logs in with the saved password.
duskterm >/tmp/app.log 2>&1 & APP=$!; window; sleep 1.5
xdotool type --delay 15 'master'; key Return; sleep 4
check unlocked_vault_logs_in "$(auths)" 2
vault_page; key Down; key Return; key Return; sleep 0.5; key Escape
[ -s "$VAULT" ]; check erase_defaults_to_keep "$?" 0
vault_page; key Down; key Return; key Down; key Return; sleep 0.5
[ -e "$VAULT" ]; check erase_vault "$?" 1
kill "$APP" "$SRV" 2>/dev/null

# --- Tabby import copies keychain passwords and never changes Tabby's entry ---
mkdir -p /tmp/tabby; export DUSKTERM_CONFIG_DIR=/tmp/dt-import; mkdir -p "$DUSKTERM_CONFIG_DIR"
printf 'version: 1\nprofiles:\n  - id: lab\n    type: ssh\n    name: lab server\n    options:\n      host: 127.0.0.1\n      port: 2222\n      user: dusk\n' > /tmp/tabby/config.yaml
echo -n tabbypw | secret-tool store --label='ssh@127.0.0.1:2222' service ssh@127.0.0.1:2222 account dusk
duskterm --import-tabby /tmp/tabby/config.yaml --apply > /tmp/import.log 2>&1
check import_copies_keychain_password "$(secret-tool lookup url "$SECRET_URL")" tabbypw
check import_keeps_tabby_entry "$(secret-tool lookup service ssh@127.0.0.1:2222 account dusk)" tabbypw
grep -q 'stored in the system keychain: 1' /tmp/import.log; check import_reports_copy "$?" 0
duskterm --import-tabby /tmp/tabby/config.yaml --apply > /tmp/import2.log 2>&1
grep -q 'Already present and kept: 1' /tmp/import2.log; check import_never_overwrites "$?" 0
# Environment: plain values as Tabby, secret ones in the keychain, resolved when the profile opens.
printf 'version: 1\nprofiles:\n  - id: dev\n    type: local\n    name: Devshell\n    options:\n      command: /bin/bash\n      env:\n        API_TOKEN: tok-123\n        WHERE: $HOME/x\n' > /tmp/tabby/env.yaml
duskterm --import-tabby /tmp/tabby/env.yaml --apply > /tmp/import3.log 2>&1
check import_env_secret_in_keychain "$(secret-tool lookup url 'secret://env/tabby:dev/API_TOKEN')" tok-123
grep -q 'tok-123' "$DUSKTERM_CONFIG_DIR/config.toml"; check import_env_secret_not_in_config "$?" 1
duskterm >/tmp/app.log 2>&1 & APP=$!; window
key ctrl+shift+e; xdotool type --delay 15 'Devshell'; sleep 0.3; key Return; sleep 1.5
xdotool type --delay 15 'echo "$API_TOKEN|$WHERE" > /tmp/t-env'; key Return; sleep 0.8
check profile_env_resolved "$(cat /tmp/t-env 2>/dev/null)" "tok-123|/root/x"
kill "$APP" 2>/dev/null

# --- login scripts, as Tabby: plain answers, and answers kept in the secret store ---
cp /tmp/dt-ssh/known_hosts "$DUSKTERM_CONFIG_DIR/known_hosts"
echo -n pw | secret-tool store --label=DuskTerm url "$SECRET_URL" username dusk
echo -n s3cret | secret-tool store --label=DuskTerm url 'secret://script/lab/1' username 'login script 2'
printf 'version = 1\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2222\nuser = "dusk"\n[[profiles.ssh.login_scripts]]\nexpect = "ssh-ok"\nsend = "echo scripted"\n[[profiles.ssh.login_scripts]]\nexpect = "scripted"\nsend = "secret:script/lab/1"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
rm -f "$DUSKTERM_CONFIG_DIR/session.toml"
test_server 2222 /tmp/ssh5.log /tmp/hostkey & SRV=$!; sleep 0.5
duskterm >/tmp/app.log 2>&1 & APP=$!; window
open_profile; sleep 2
grep -q '^data:echo scripted\\n$' /tmp/ssh5.log; check login_script_answers_prompt "$?" 0
grep -q '^data:s3cret\\n$' /tmp/ssh5.log; check login_script_secret_from_store "$?" 0
grep -q 's3cret' "$DUSKTERM_CONFIG_DIR/config.toml"; check login_script_secret_not_in_config "$?" 1
kill "$APP" "$SRV" 2>/dev/null

# --- SFTP panel, as Tabby: on the tab's connection, at the shell directory ---
mkdir -p /tmp/sftp-root/files/sub /tmp/pick/up /tmp/pick/folder
echo hello > /tmp/sftp-root/files/hello.txt; echo new > /tmp/pick/up/new.txt; echo a > /tmp/pick/folder/a.txt
printf 'version = 1\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2222\nuser = "dusk"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
rm -f "$DUSKTERM_CONFIG_DIR/session.toml"
echo -n pw | secret-tool store --label=DuskTerm url "$SECRET_URL" username dusk
test_server 2222 /tmp/ssh6.log /tmp/hostkey & SRV=$!; sleep 0.5
printf '#!/bin/sh\necho edited >> "$1"\n' > /tmp/edit.sh; chmod +x /tmp/edit.sh
EDITOR=/tmp/edit.sh DUSKTERM_TEST_PICK=/tmp/pick duskterm >/tmp/app.log 2>&1 & APP=$!; window
open_profile; sleep 1
palette() { key ctrl+shift+p; xdotool type --delay 15 "$1"; sleep 0.3; key Return; sleep 1; }
palette 'Open SFTP panel'
grep -q '^sftp' /tmp/ssh6.log; check sftp_opens_on_the_connection "$?" 0
check sftp_needs_no_second_login "$(grep -c '^auth' /tmp/ssh6.log)" 1
# The listing must be loaded before the arrow keys select a row.
key Return; sleep 2
key Down; key Down; key Return; sleep 1.5
check sftp_downloads_a_file "$(cat /tmp/pick/hello.txt 2>/dev/null)" hello
palette 'SFTP: Upload files'; sleep 1
check sftp_uploads_files "$(cat /tmp/sftp-root/files/new.txt 2>/dev/null)" new
palette 'SFTP: Create directory'; xdotool type --delay 15 'made'; key Return; sleep 1
[ -d /tmp/sftp-root/files/made ]; check sftp_creates_a_directory "$?" 0
palette 'SFTP: Upload folder'; sleep 1
check sftp_uploads_a_folder "$(cat /tmp/sftp-root/files/folder/a.txt 2>/dev/null)" a
key Down; key Delete; key Return; sleep 0.5
[ -d /tmp/sftp-root/files/folder ]; check sftp_delete_defaults_to_cancel "$?" 0
key Delete; key Down; key Return; sleep 1
[ -d /tmp/sftp-root/files/folder ]; check sftp_deletes_a_directory "$?" 1
# Editing: the copy opens in $EDITOR in a new tab, and each save is uploaded back.
key Down; key Down; key Down
palette 'SFTP: Edit file'; sleep 2
check sftp_edit_uploads_saves "$(tail -1 /tmp/sftp-root/files/hello.txt)" edited
key alt+2; sleep 0.5
# Elevation: the saved login password is tried first, then sudo's password is asked.
palette 'SFTP: Elevate to superuser'; sleep 2
xdotool type --delay 15 'rootpw'; key Return; sleep 2
grep -q '^sudo-refused' /tmp/ssh6.log; check sftp_sudo_tries_saved_password_first "$?" 0
grep -q '^sudo-sftp' /tmp/ssh6.log; check sftp_elevates_with_sudo "$?" 0
palette 'SFTP: Create directory'; xdotool type --delay 15 'rootdir'; key Return; sleep 1
[ -d /tmp/sftp-root/files/rootdir ]; check sftp_works_after_elevation "$?" 0
key Escape; sleep 0.5
xdotool type --delay 15 'zq'; sleep 0.5
grep -q '^data:z' /tmp/ssh6.log; check sftp_escape_returns_to_terminal "$?" 0
kill "$APP" "$SRV" 2>/dev/null
# --- Verify host keys off, as Tabby's ssh.verifyHostKeys: no trust prompt, nothing stored ---
sleep 0.5
export DUSKTERM_CONFIG_DIR=/tmp/dt-noverify; mkdir -p "$DUSKTERM_CONFIG_DIR"
printf 'version = 1\n[ssh]\nverify_host_keys = false\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2229\nuser = "dusk"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
test_server 2229 /tmp/ssh9.log /tmp/hostkey9 & SRV=$!; sleep 0.5
duskterm >/tmp/app.log 2>&1 & APP=$!; window
open_profile
xdotool type --delay 15 'pw'; sleep 0.2; key Return; sleep 1
check noverify_connects_without_prompt "$(grep -c '^auth' /tmp/ssh9.log)" 1
[ -e "$DUSKTERM_CONFIG_DIR/known_hosts" ]; check noverify_stores_no_key "$?" 1
kill "$APP" "$SRV" 2>/dev/null
# --- Tabby's SSH toolbar: Reconnect after the server side went away, and on an open session ---
sleep 0.5
export DUSKTERM_CONFIG_DIR=/tmp/dt-bar; mkdir -p "$DUSKTERM_CONFIG_DIR"
printf 'version = 1\n[ssh]\nverify_host_keys = false\n[[profiles]]\nid = "lab"\nname = "lab server"\n[profiles.ssh]\nhost = "127.0.0.1"\nport = 2222\nuser = "dusk"\n' > "$DUSKTERM_CONFIG_DIR/config.toml"
echo -n pw | secret-tool store --label=DuskTerm url "$SECRET_URL" username dusk
bar_click() {
  local at; at=$(grep "^$1 " /tmp/bar.txt | tail -1 | awk '{printf "%.0f %.0f", $2, $3}')
  [ -n "$at" ] || { echo "bar_click: no $1 button"; return; }
  xdotool mousemove --window "$W" $at click 1; sleep 0.8
}
prompts() { grep -c 'ssh-ok\$' /tmp/screen.txt; }
rm -f /tmp/bar.txt /tmp/screen.txt
test_server 2222 /tmp/ssh7.log /tmp/hostkey & SRV=$!; sleep 0.5
DUSKTERM_TEST_BAR=/tmp/bar.txt DUSKTERM_TEST_SCREEN=/tmp/screen.txt duskterm >/tmp/app.log 2>&1 & APP=$!; window
open_profile; sleep 1.5
check bar_session_opens "$(prompts)" 1
grep -q '^Sftp ' /tmp/bar.txt; check bar_offers_sftp_while_open "$?" 0
kill "$SRV"; sleep 1
test_server 2222 /tmp/ssh7.log /tmp/hostkey & SRV=$!; sleep 0.5
bar_click Reconnect; sleep 2
check bar_reconnects_after_server_loss "$(grep -c '^auth' /tmp/ssh7.log)" 2
check bar_reconnect_shows_new_prompt "$(prompts)" 2
# Reconnect on an open session replaces it; the old one's end must not close the new one.
bar_click Reconnect; sleep 2
check bar_reconnects_open_session "$(grep -c '^auth' /tmp/ssh7.log)" 3
xdotool type --delay 15 'wq'; sleep 0.8
grep -q '^data:w' /tmp/ssh7.log; check bar_reconnected_session_works "$?" 0
kill "$APP" "$SRV" 2>/dev/null
[ "$FAILED" -ne 0 ] && tail -5 /tmp/app.log
exit "$FAILED"
