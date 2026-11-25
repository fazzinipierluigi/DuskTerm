#!/bin/bash
# The interface in Italian, as the owner uses Tabby: settings pages read from Tabby's catalog.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-i18n DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_DUMP=$T/dump.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
printf 'version = 1\n[general]\nlanguage = "it-IT"\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 0.5
key ctrl+comma
check italian_page_title "$(sed -n 's/^page_title=//p' $T/dump.txt)" "Applicazione"
if [ -d /out ]; then
  for i in $(seq 0 11); do import -window root "/out/it-$(printf %02d "$i").png"; key Tab; done
fi
# The Language row switches back to English at once.
key Escape; key ctrl+comma; key Return; key Up; key Return; sleep 1
check language_saved "$(grep -c 'language = "en-US"' "$CONFIG")" 1
check english_again "$(sed -n 's/^page_title=//p' $T/dump.txt)" "Application"
[ "$FAILED" -ne 0 ] && { cat $T/dump.txt; tail -5 $T/app.log; }
kill "$APP" 2>/dev/null
exit $FAILED
