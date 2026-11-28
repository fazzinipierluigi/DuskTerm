#!/bin/bash
# Updater with real X11 input: a local feed signed with a throwaway key offers a "newer" copy of
# the binary; "Check for updates" on the Application page downloads it, replaces the binary and
# restarts it. The restarted process is the second start: it reports the installed version
# (DUSKTERM_TEST_VERSION, set by the restart in test-hooks builds only, since a flow cannot
# build a second version) and finds nothing newer.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-upd DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_DUMP=$T/dump.txt DUSKTERM_TEST_UPDATER_DUMP=$T/updater.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
row() { for _ in 1 2 3 4 5; do v=$(sed -n 's/^row=//p' $T/dump.txt); [ -n "$v" ] && break; sleep 0.2; done; echo "$v"; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 1; }
# Waits up to $2 tenths of a second for a line in the updater dump.
seen() { for _ in $(seq 1 "$2"); do grep -qx "$1" $T/updater.txt 2>/dev/null && return 0; sleep 0.1; done; return 1; }

# The installed copy lives in a writable folder, as a user's own download would.
APPDIR=$T/app FEED=$T/feed; mkdir -p $APPDIR $FEED
cp /usr/local/bin/duskterm $APPDIR/duskterm; chmod 755 $APPDIR/duskterm
# The "newer" binary: the same program with a marker appended (an ELF ignores trailing bytes).
cp $APPDIR/duskterm $FEED/duskterm-new; printf 'DUSKTERM-UPDATE-TEST' >> $FEED/duskterm-new
SHA=$(sha256sum $FEED/duskterm-new | cut -d' ' -f1); SIZE=$(stat -c %s $FEED/duskterm-new)
printf '{"version":"0.0.1","targets":{"x86_64-unknown-linux-gnu":{"url":"http://127.0.0.1:8765/duskterm-new","sha256":"%s","size":%s}}}' "$SHA" "$SIZE" > $FEED/latest.json
# A throwaway ed25519 key made for this run; the app trusts it only through the test hook.
openssl genpkey -algorithm ed25519 -out $T/feed.pem 2>/dev/null
openssl pkeyutl -sign -inkey $T/feed.pem -rawin -in $FEED/latest.json -out $FEED/latest.json.sig
export DUSKTERM_TEST_UPDATER_KEY=$(openssl pkey -in $T/feed.pem -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n')
check signature_is_64_bytes "$(stat -c %s $FEED/latest.json.sig)" 64
python3 -m http.server 8765 --bind 127.0.0.1 --directory $FEED >$T/http.log 2>&1 & HTTP=$!
# Leftovers of an earlier update and of a killed download: the first start removes them.
printf 'old' > $APPDIR/duskterm.old; printf 'partial' > $APPDIR/.duskterm-update-999999999-0

printf 'version = 1\n[modules]\nupdater = true\n' > "$CONFIG"
$APPDIR/duskterm >$T/app.log 2>&1 & APP=$!; window
seen 'started 0.0.0' 50; check first_start_reports_its_version "$?" 0
sleep 0.5
check leftovers_removed_at_start "$(ls -A $APPDIR | LC_ALL=C sort | tr '\n' ' ')" ".duskterm-update.lock duskterm "

key ctrl+comma; sleep 0.5
for _ in $(seq 1 12); do [ "$(row)" = "Update feed" ] && break; key Down; done
check reached_update_feed "$(row)" "Update feed"
key Return; sleep 0.4; xdotool type --delay 20 'http://127.0.0.1:8765/latest.json'; sleep 0.4; key Return; sleep 0.6
grep -q '^url = "http://127.0.0.1:8765/latest.json"' "$CONFIG"; check feed_url_saved "$?" 0
key Down; check reached_check_button "$(row)" "Check for updates"
key Return
seen 'available 0.0.1' 100; check update_offered "$?" 0
[ -d /out ] && import -window root /out/updater-question.png
# Tabby's question starts on Update.
key Return
seen 'restarting' 300; check installed_and_restarting "$?" 0
grep -q '^last_check = [0-9]' "$CONFIG"; check last_check_saved "$?" 0
seen 'started 0.0.1' 100; check new_process_reports_new_version "$?" 0
sleep 1
kill -0 $APP 2>/dev/null; check old_process_exited "$?" 1
check binary_replaced "$(sha256sum $APPDIR/duskterm | cut -d' ' -f1)" "$SHA"
check no_old_after_second_start "$(ls -A $APPDIR | LC_ALL=C sort | tr '\n' ' ')" ".duskterm-update.lock duskterm "
NEW=$(pgrep -x duskterm | head -1)
check new_process_runs_the_new_file "$(readlink /proc/$NEW/exe 2>/dev/null)" "$APPDIR/duskterm"

# The restarted process finds nothing newer.
window
key ctrl+shift+p; xdotool type --delay 20 'Check for updates'; sleep 0.4; key Return
seen 'notice DuskTerm is up to date' 100; check second_check_up_to_date "$?" 0
[ -d /out ] && import -window root /out/updater-up-to-date.png

if [ "$FAILED" -ne 0 ]; then cat $T/updater.txt; tail -20 $T/app.log; fi
[ -n "$NEW" ] && kill "$NEW" 2>/dev/null
kill $APP $HTTP 2>/dev/null
exit "$FAILED"
