#!/bin/bash
# Settings tab as Tabby's, with real X11 input: sidebar order, toggles and choices saved,
# a screenshot of every section in /out when mounted.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-set DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_DUMP=$T/dump.txt DUSKTERM_TEST_TABS=$T/tabs.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
window() { for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done; xdotool windowfocus "$W" 2>/dev/null; sleep 0.5; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
# The dump is rewritten on every change: retry a read that lands between truncate and write.
selected() { for _ in 1 2 3 4 5; do v=$(sed -n 's/^selected=//p' $T/dump.txt); [ -n "$v" ] && break; sleep 0.2; done; echo "$v"; }
# Heavy pages (previews, scheme lists) render slowly under llvmpipe: each Tab waits for the dump
# to show the next section, so keys never pile up and overshoot the wanted one.
goto_section() {
  for _ in $(seq 1 30); do
    local before; before=$(selected)
    [ "$before" = "$1" ] && break
    xdotool key --clearmodifiers Tab
    for _ in $(seq 1 100); do now=$(selected); [ -n "$now" ] && [ "$now" != "$before" ] && break; sleep 0.05; done
  done
  sleep 0.3
}
printf 'version = 1\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!; window

key ctrl+comma; sleep 0.3
check sidebar_order_matches_tabby "$(grep -v '=' $T/dump.txt | tr '\n' ',')" "Application,Appearance,Profiles & connections,Terminal,|,Color scheme,Config sync,Hotkeys,Plugins,SSH,Vault,Window,Config file,AI assistant,Quick commands,Highlight,Title control,Background,"
# Screenshots of every section, moving down the sidebar with Tab.
if [ -d /out ]; then
  for i in $(seq 0 16); do import -window root "/out/settings-$(printf %02d "$i").png"; key Tab; done
fi
key Escape; key ctrl+comma
# Window: "Hide tab index" is a toggle; Space flips it on the selected row.
goto_section "Window"
SECTION=$(selected)
check reached_window_section "$SECTION" Window
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
  [ "$(sed -n 's/^row=//p' $T/dump.txt)" = "Hide tab index" ] && break; key Down
done
key space; sleep 1
grep -q 'hide_tab_index = true' "$CONFIG"; check toggle_saves "$?" 0
row() { sed -n 's/^row=//p' $T/dump.txt; }
goto() { for _ in $(seq 1 30); do [ "$(row)" = "$1" ] && return; key Up; done; }
# Tabs location is Tabby's button group: Enter picks the next button.
goto 'Tabs location'
key Return; sleep 1
grep -q 'tabs_location = "bottom"' "$CONFIG"; check radio_saves_choice "$?" 0
key Left; sleep 1
grep -q 'tabs_location = "top"' "$CONFIG"; check radio_left_goes_back "$?" 0
# Tabby's headings (Tabs, Panes, Hacks) are never a keyboard row.
SEEN=""
for _ in $(seq 1 22); do key Down; SEEN="$SEEN|$(row)"; done
echo "$SEEN" | grep -qE '\|(Tabs|Panes|Hacks)(\||$)'; check headings_are_skipped "$?" 1
goto 'Window frame'
key Left; sleep 1
grep -q 'frame = "native"' "$CONFIG"; check window_frame_saved "$?" 0
goto 'Spaciness'
key Right; sleep 1
grep -q 'spaciness = 1.1' "$CONFIG"; check spaciness_steps_by_tenth "$?" 0
key Escape
# Color scheme: Tabby's mode switch and palette toggles, then a screenshot of the lists.
key ctrl+comma
goto_section "Color scheme"
check reached_color_scheme "$(selected)" "Color scheme"
check scheme_first_row "$(row)" "Switch color scheme"
key Right; sleep 1
grep -q 'color_scheme_mode = "light"' "$CONFIG"; check scheme_mode_saved "$?" 0
key Down; key space; sleep 1
grep -q 'palette_generate = true' "$CONFIG"; check palette_generate_saved "$?" 0
[ -d /out ] && import -window root /out/color-scheme.png
key Escape
# Appearance: the font picker lists installed families; choosing one saves it. Run this flow
# with --network none: the Nerd Fonts list is then empty and nothing is downloaded.
key ctrl+comma; key Tab
check font_first_row "$(row)" "Font"
key Return
for _ in $(seq 1 50); do grep -q '^picker=open' $T/dump.txt && break; sleep 0.2; done
check font_picker_opens "$(grep -c '^picker=open' $T/dump.txt)" 1
xdotool type --delay 30 'DejaVu Sans Mono'; sleep 0.5; key Return; sleep 1
grep -q 'font_family = "DejaVu Sans Mono"' "$CONFIG"; check font_choice_saved "$?" 0
key Escape
[ -d /out ] && import -window root /out/font-dejavu.png
# Tabby's tab context menu: right click a tab, then "Close other tabs".
key ctrl+shift+t; key ctrl+shift+t; sleep 0.5
BEFORE=$(cat $T/tabs.txt)
xdotool mousemove --window "$W" 120 19 click 3; sleep 0.5
key Down; key Return; sleep 1
check tab_menu_closes_other_tabs "$BEFORE>$(cat $T/tabs.txt)" "3>1"
# Hotkeys: Tabby's table. Enter records a key added to the first action; Delete removes it.
key ctrl+comma
goto_section "Hotkeys"
check reached_hotkeys "$(selected)" "Hotkeys"
key Return; key F7; sleep 1.5
check hotkey_recorded_in_table "$(grep -c '"F7"' "$CONFIG")" 1
# A sequence: two chords pressed within a second become one hotkey.
key Down; key Return; xdotool key --clearmodifiers ctrl+k ctrl+s; sleep 1.8
check hotkey_sequence_recorded "$(grep -c '"Ctrl-K Ctrl-S"' "$CONFIG")" 1
key Up
[ -d /out ] && import -window root /out/hotkeys.png
key Delete; sleep 1
check hotkey_removed "$(grep -c '"F7"' "$CONFIG")" 0
key Escape
# Plugins: Tabby's Installed list; Enter turns the selected module on or off.
key ctrl+comma
goto_section "Plugins"
check reached_plugins "$(selected)" "Plugins"
key Return; sleep 1
check module_toggle_from_plugins "$(grep -c '^\[modules\]' "$CONFIG")" 1
[ -d /out ] && import -window root /out/plugins.png
# Config file: the page shows the file and whether it parses.
goto_section "Config file"
check reached_config_file "$(selected)" "Config file"
check config_file_valid "$(sed -n 's/^config_check=//p' $T/dump.txt)" ok
[ -d /out ] && import -window root /out/config-file.png
cp "$CONFIG" $T/good.toml; echo 'version = = 1' >> "$CONFIG"; sleep 2; key Down
check config_editor_rejects_invalid_syntax "$(sed -n 's/^config_check=//p' $T/dump.txt)" invalid
cp $T/good.toml "$CONFIG"; sleep 2
key Escape
kill "$APP" 2>/dev/null; sleep 1
# Startup: with Auto-open off and nothing to restore, the window starts without tabs.
printf 'version = 1\n[general]\nrecover_tabs = false\n[terminal]\nauto_open = false\n' > "$CONFIG"
rm -f $T/tabs.txt
duskterm >>$T/app.log 2>&1 & APP=$!; window; sleep 1
check auto_open_off_starts_empty "$(cat $T/tabs.txt 2>/dev/null || echo 0)" 0
[ -d /out ] && import -window root /out/auto-open-off.png
[ "$FAILED" -ne 0 ] && { cat $T/dump.txt; grep -A3 -E "^\[appearance\]" "$CONFIG"; tail -5 $T/app.log; }
kill "$APP" 2>/dev/null
exit $FAILED
