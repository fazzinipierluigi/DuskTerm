#!/bin/bash
# Settings tab as Tabby's, with real X11 input: sidebar order, toggles and choices saved,
# a screenshot of every section in /out when mounted.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-set DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_DUMP=$T/dump.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
printf 'version = 1\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!; window

key ctrl+comma; sleep 0.3
check sidebar_order_matches_tabby "$(grep -v '=' $T/dump.txt | tr '\n' ',')" "Application,Appearance,Profiles & connections,Terminal,|,Color scheme,Config sync,Hotkeys,Plugins,SSH,Vault,Window,Config file,"
# Screenshots of every section, moving down the sidebar with Tab.
if [ -d /out ]; then
  for i in $(seq 0 11); do import -window root "/out/settings-$(printf %02d "$i").png"; key Tab; done
fi
key Escape; key ctrl+comma
# Window: "Hide tab index" is a toggle; Space flips it on the selected row.
for _ in 1 2 3 4 5 6 7 8 9 10; do key Tab; done
SECTION=$(sed -n 's/^selected=//p' $T/dump.txt)
check reached_window_section "$SECTION" Window
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
  [ "$(sed -n 's/^row=//p' $T/dump.txt)" = "Hide tab index" ] && break; key Down
done
key space; sleep 1
grep -q 'hide_tab_index = true' "$CONFIG"; check toggle_saves "$?" 0
# Tabs location is a choice: Enter opens the menu, Down and Enter pick the next entry.
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
  [ "$(sed -n 's/^row=//p' $T/dump.txt)" = "Tabs location" ] && break; key Up
done
key Return; sleep 0.3; key Down; key Return; sleep 1
grep -q 'tabs_location = "bottom"' "$CONFIG"; check select_saves_choice "$?" 0
kill "$APP" 2>/dev/null
exit $FAILED
