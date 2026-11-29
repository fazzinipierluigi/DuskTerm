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
# Each check waits up to 20 s for the app to reach the wanted state, instead of a fixed sleep:
# a heavy page can take a second or more to redraw under llvmpipe on a loaded machine.
wait_for() { local want=$1 v; shift; for _ in $(seq 1 100); do v=$("$@"); [ "$v" = "$want" ] && break; sleep 0.2; done; echo "$v"; }
count() { grep -c -- "$1" "$CONFIG"; }
row() { sed -n 's/^row=//p' $T/dump.txt; }
tabs() { cat $T/tabs.txt 2>/dev/null; }
config_check() { sed -n 's/^config_check=//p' $T/dump.txt; }
# Presses KEY until the dump names ROW, waiting for the dump to change after each press.
move_to() {
  for _ in $(seq 1 30); do
    local before; before=$(row)
    [ "$before" = "$2" ] && return
    xdotool key --clearmodifiers "$1"
    for _ in $(seq 1 100); do now=$(row); [ -n "$now" ] && [ "$now" != "$before" ] && break; sleep 0.05; done
  done
}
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

# Terminal and tab bar padding: the terminal is inset by `terminal.padding` (15 px, Tabby's
# margin max(0, 30 px x spaciness - 15 px) in `baseTerminalTab.component.scss`), and the tab bar
# ends are inset by the same value, so the first tab lines up with the prompt below it.
# bright X0 Y0 W H prints the first column and first row, relative to the window, of the pixels
# brighter than half white inside that area (text on the dark default scheme), or "none".
bright() {
  eval "$(xdotool getwindowgeometry --shell "$W")"
  import -window root png:- | convert png:- -crop "${3}x${4}+$((X + $1))+$((Y + $2))" txt:- 2>/dev/null |
    awk -F'[ ,:()]+' -v x0="$1" -v y0="$2" 'NR > 1 && 0.299 * $3 + 0.587 * $4 + 0.114 * $5 > 128 {
      if (mx == "" || $1 < mx) mx = $1; if (my == "" || $2 < my) my = $2 }
      END { if (mx == "") print "none"; else print mx + x0, my + y0 }'
}
# The prompt: the first text pixel in the pane, below the 38 px tab bar.
prompt_at() { bright 0 38 300 120; }
for _ in $(seq 1 100); do P=$(prompt_at); [ "$P" != none ] && break; sleep 0.2; done
read -r PX PY <<< "$P"
check prompt_inside_padding "$([ "$P" != none ] && [ "$PX" -ge 15 ] && [ "$((PY - 38))" -ge 15 ] && echo yes || echo "no:$P")" yes
# span X0 Y0 W H prints the first and last column, relative to the window, of the pixels in that
# area whose luminance differs by more than 20 from the empty tab bar (the drag area 300 px from
# the right edge), or "none".
span() {
  eval "$(xdotool getwindowgeometry --shell "$W")"
  import -window root png:- | convert png:- -crop "${WIDTH}x38+$X+$Y" txt:- 2>/dev/null |
    awk -F'[ ,:()]+' -v x0="$1" -v y0="$2" -v w="$3" -v h="$4" -v rx="$((WIDTH - 300))" '
      NR > 1 { l[$1 "," $2] = 0.299 * $3 + 0.587 * $4 + 0.114 * $5 }
      END { bg = l[rx ",19"]
        for (x = x0; x < x0 + w; x++) for (y = y0; y < y0 + h; y++) { d = l[x "," y] - bg; if (d < 0) d = -d
          if (d > 20) { if (mn == "") mn = x; mx = x } }
        if (mn == "") print "none"; else print mn, mx }'
}
eval "$(xdotool getwindowgeometry --shell "$W")"
# The first tab's left edge: the current-tab indicator, 2 px on the tab's top edge.
TAB=$(span 0 0 100 2); TL=${TAB%% *}
check first_tab_after_padding "$([ "$TAB" != none ] && [ "$TL" -ge 15 ] && [ "$TL" -le 16 ] && echo yes || echo "no:$TAB prompt:$PX")" yes
# The last element on the right (the settings button) ends inside the padding.
END_AT=$(span $((WIDTH - 120)) 8 120 22); RE=${END_AT##* }
check bar_end_before_padding "$([ "$END_AT" != none ] && [ "$RE" -le $((WIDTH - 15)) ] && echo yes || echo "no:$END_AT width:$WIDTH")" yes
# A 13-character title on an inactive, unhovered tab is shown whole. The title has 106 px
# (200 - 2 x 10 padding - 22 index - 2 x 26 buttons) and 13 px JetBrains Mono cells are 7.8 px,
# so it ends before the clip at the tab's left + 138 px.
xdotool type --delay 20 "PROMPT_COMMAND=; printf '\\033]0;WWWWWWWWWWWWW\\007'"; key Return
key ctrl+shift+t
check second_tab_opened "$(wait_for 2 tabs)" 2
xdotool mousemove --window "$W" 500 400; sleep 0.5
title_end() { span "$TL" 8 200 22 | cut -d' ' -f2; }
for _ in $(seq 1 50); do E=$(title_end); [ -n "$E" ] && [ "$E" != none ] && [ "$E" -ge $((TL + 120)) ] && break; sleep 0.2; done
check title_fully_visible "$([ -n "$E" ] && [ "$E" != none ] && [ "$E" -ge $((TL + 120)) ] && [ "$E" -lt $((TL + 137)) ] && echo yes || echo "no:$(span "$TL" 8 200 22) tab:$TL")" yes
[ -d /out ] && import -window root /out/padding.png
# Tabs still work after the inset: the close button on hover and a middle click close a tab.
xdotool mousemove --window "$W" $((TL + 300)) 19; sleep 0.5
[ -d /out ] && import -window root /out/tab-hover.png
# The close button is the last in the tab, 26 px wide, before its 10 px right padding.
xdotool mousemove --window "$W" $((TL + 400 - 10 - 13)) 19 click 1
check hover_close_button_closes "$(wait_for 1 tabs)" 1
key ctrl+shift+t
check third_tab_opened "$(wait_for 2 tabs)" 2
xdotool mousemove --window "$W" $((TL + 300)) 19 click 2
check middle_click_closes "$(wait_for 1 tabs)" 1
xdotool mousemove --window "$W" 500 400

key ctrl+comma; sleep 0.3
# Module pages follow, only for the modules that are on: Quick commands and Save output by default, after the built-in pages as Tabby plugin pages.
check sidebar_order_matches_tabby "$(grep -v '=' $T/dump.txt | tr '\n' ',')" "Application,Appearance,Profiles & connections,Terminal,|,Color scheme,Config sync,Hotkeys,Plugins,SSH,Vault,Window,Config file,Quick commands,Save output,"
# Screenshots of every section, moving down the sidebar with Tab.
if [ -d /out ]; then
  for i in $(seq 0 16); do import -window root "/out/settings-$(printf %02d "$i").png"; key Tab; done
fi
key Escape; key ctrl+comma
# Window: "Hide tab index" is a toggle; Space flips it on the selected row.
goto_section "Window"
SECTION=$(selected)
check reached_window_section "$SECTION" Window
move_to Down "Hide tab index"
key space
check toggle_saves "$(wait_for 1 count 'hide_tab_index = true')" 1
goto() { move_to Up "$1"; }
# Tabs location is Tabby's button group: Enter picks the next button.
goto 'Tabs location'
key Return
check radio_saves_choice "$(wait_for 1 count 'tabs_location = "bottom"')" 1
key Left
check radio_left_goes_back "$(wait_for 1 count 'tabs_location = "top"')" 1
# Tabby's headings (Tabs, Panes, Hacks) are never a keyboard row.
SEEN=""
for _ in $(seq 1 22); do key Down; SEEN="$SEEN|$(row)"; done
echo "$SEEN" | grep -qE '\|(Tabs|Panes|Hacks)(\||$)'; check headings_are_skipped "$?" 1
goto 'Window frame'
key Left
check window_frame_saved "$(wait_for 1 count 'frame = "native"')" 1
goto 'Spaciness'
key Right
check spaciness_steps_by_tenth "$(wait_for 1 count 'spaciness = 1.1')" 1
# Tabby's Theme dropdown with the owner's built-in themes: Dusk Term (2026-11-27), the default,
# then the eight of 2026-11-26. Every theme keeps its own chrome over the dark Dusk scheme.
tab_bar_pixel() {
  eval "$(xdotool getwindowgeometry --shell "$W")"
  # Capture the whole screen, then crop: a 1x1 grab straight from the X server came back with
  # its green and blue swapped under Xvfb.
  import -window root png:- | convert png:- -crop "1x1+$((X + 520))+$((Y + 8))" txt:- 2>/dev/null | sed -n 's/.*#\([0-9A-Fa-f]\{6\}\).*/\1/p' | head -1
}
tab_bar_upper() { tab_bar_pixel | tr a-f A-F; }
# How many window pixels have exactly the color $1: the primary color fills the current-tab
# indicator and the toggles that are on.
color_count() {
  eval "$(xdotool getwindowgeometry --shell "$W")"
  import -window root png:- | convert png:- -crop "${WIDTH}x${HEIGHT}+$X+$Y" txt:- 2>/dev/null | grep -ic "#$1"
}
THEMES=$DUSKTERM_CONFIG_DIR/themes
check themes_folder_created "$([ -d "$THEMES" ] && echo yes)" yes
check default_theme_is_dusk_term "$(wait_for 131313 tab_bar_upper)" 131313
# A broken theme file shows its error notice at the top of the page, in every screenshot.
printf 'version = 1\nname = "Broken"\nchrome = "#12345"\n' > "$THEMES/broken.toml"
status_names() { sed -n 's/^status=//p' $T/dump.txt | grep -o 'broken.toml' | head -1; }
check broken_theme_file_notice "$(wait_for broken.toml status_names)" broken.toml
goto 'Theme'
# "Follow the system theme" (2026-11-27), before Dusk Term: Dark theme and Light theme rows
# appear under Theme, and the tab bar is Dusk Term's or Light Raccoon's by the system preference.
key Left
check theme_follow_system_saved "$(wait_for 1 count 'theme = "Follow the system theme"')" 1
SYSTEM_PIXEL=$(tab_bar_upper)
check follow_system_tab_bar "$(case $SYSTEM_PIXEL in 131313|F4F8FA) echo yes ;; *) echo "no:$SYSTEM_PIXEL" ;; esac)" yes
echo "follow_system_tab_bar_pixel: $SYSTEM_PIXEL"
move_to Down 'Dark theme'
check follow_system_dark_row "$(row)" 'Dark theme'
move_to Down 'Light theme'
check follow_system_light_row "$(row)" 'Light theme'
[ -d /out ] && import -window root /out/theme-follow-system.png
move_to Up 'Theme'
key Left
check theme_follow_saved "$(wait_for 1 count 'theme = "Follow the color scheme"')" 1
FOLLOW_PIXEL=$(tab_bar_upper)
key Right
check theme_follow_system_again "$(wait_for 1 count 'theme = "Follow the system theme"')" 1
OWNER=("Dusk Term" "Dusk Raccoon" "Light Raccoon" "Charcoal" "Warm Paper" "Deep Raccoon" "Shallow Raccoon" "Focus Dark" "Focus Light")
BARS=(131313 0A1924 F4F8FA 1C1B19 F5F2EB 0B1D2B F4F7F9 1C2026 F3EFE6)
for i in "${!OWNER[@]}"; do
  name=${OWNER[$i]}; slug=$(echo "$name" | tr 'A-Z ' 'a-z-')
  key Right
  # Anchored: dark_theme and light_theme hold "Dusk Term" and "Light Raccoon" too.
  check "theme_${slug//-/_}_saved" "$(wait_for 1 count "^theme = \"$name\"")" 1
  check "theme_${slug//-/_}_tab_bar" "$(wait_for "${BARS[$i]}" tab_bar_upper)" "${BARS[$i]}"
  sleep 0.5
  [ -d /out ] && import -window root "/out/theme-$slug.png"
  case $name in
    "Dusk Term") check surface_dusk_term "$([ "$(color_count 242424)" -ge 3000 ] && echo yes || echo "no:$(color_count 242424)")" yes ;;
    "Dusk Raccoon") check primary_dusk_raccoon "$([ "$(color_count 4EA8DE)" -ge 300 ] && echo yes || echo "no:$(color_count 4EA8DE)")" yes ;;
    "Light Raccoon") check primary_light_raccoon "$([ "$(color_count 113E5D)" -ge 300 ] && echo yes || echo "no:$(color_count 113E5D)")" yes ;;
  esac
done
check theme_changes_tab_bar "$([ -n "$FOLLOW_PIXEL" ] && [ "$FOLLOW_PIXEL" != F4F8FA ] && echo yes || echo "no:$FOLLOW_PIXEL")" yes
for _ in "${OWNER[@]}"; do key Left; done
key Left
check theme_back_to_follow "$(wait_for 1 count 'theme = "Follow the color scheme"')" 1
# Custom UI themes: a file in the themes folder joins the dropdown after the built-ins, a broken
# file is named in a notice, and editing the chosen theme repaints the tab bar without a restart.
printf 'version = 1\nname = "Forest"\nchrome = "#204020"\n' > "$THEMES/forest.toml"
choices() { sed -n 's/^choices=//p' $T/dump.txt; }
ALL='Follow the color scheme|Follow the system theme|Dusk Term|Dusk Raccoon|Light Raccoon|Charcoal|Warm Paper|Deep Raccoon|Shallow Raccoon|Focus Dark|Focus Light|Forest'
key Return
check custom_theme_in_dropdown "$(wait_for "$ALL" choices)" "$ALL"
for _ in $(seq 1 11); do key Down; done; key Return
check custom_theme_saved "$(wait_for 1 count 'theme = "Forest"')" 1
check custom_theme_colors_tab_bar "$(wait_for 204020 tab_bar_upper)" 204020
[ -d /out ] && import -window root /out/theme-custom.png
printf 'version = 1\nname = "Forest"\nchrome = "#602060"\n' > "$THEMES/forest.toml"
check custom_theme_live_reload "$(wait_for 602060 tab_bar_upper)" 602060
for _ in $(seq 1 11); do key Left; done
check custom_theme_back_to_follow "$(wait_for 1 count 'theme = "Follow the color scheme"')" 1
rm -f "$THEMES/forest.toml" "$THEMES/broken.toml"
check broken_theme_notice_cleared "$(wait_for '' status_names)" ''
key Escape
# Color scheme: Tabby's mode switch and palette toggles, then a screenshot of the lists.
key ctrl+comma
goto_section "Color scheme"
check reached_color_scheme "$(selected)" "Color scheme"
check scheme_first_row "$(wait_for 'Switch color scheme' row)" "Switch color scheme"
key Right
check scheme_mode_saved "$(wait_for 1 count 'color_scheme_mode = "light"')" 1
key Down; key space
check palette_generate_saved "$(wait_for 1 count 'palette_generate = true')" 1
[ -d /out ] && import -window root /out/color-scheme.png
key Escape
# Appearance: the Padding row steps by one pixel and saves.
key ctrl+comma; key Tab
check padding_page "$(wait_for "Terminal font" row)" "Terminal font"
move_to Down "Padding"
check padding_row_reached "$(row)" "Padding"
key Right
check padding_row_saves "$(wait_for 1 count '^padding = 16')" 1
key Escape
# Appearance: the font picker lists installed families; choosing one saves it. Run this flow
# with --network none: the Nerd Fonts list is then empty and nothing is downloaded.
key ctrl+comma; key Tab
check font_first_row "$(wait_for "Terminal font" row)" "Terminal font"
key Return
for _ in $(seq 1 50); do grep -q '^picker=open' $T/dump.txt && break; sleep 0.2; done
check font_picker_opens "$(grep -c '^picker=open' $T/dump.txt)" 1
xdotool type --delay 30 'DejaVu Sans Mono'; sleep 0.5; key Return
check font_choice_saved "$(wait_for 1 count 'font_family = "DejaVu Sans Mono"')" 1
key Escape
[ -d /out ] && import -window root /out/font-dejavu.png
# Tabby's tab context menu: right click a tab, then "Close other tabs".
key ctrl+shift+t; key ctrl+shift+t; sleep 0.5
BEFORE=$(wait_for 3 tabs)
xdotool mousemove --window "$W" 120 19 click 3; sleep 0.5
key Down; key Return
check tab_menu_closes_other_tabs "$BEFORE>$(wait_for 1 tabs)" "3>1"
# Hotkeys: Tabby's table. Enter records a key added to the first action; Delete removes it.
key ctrl+comma
goto_section "Hotkeys"
check reached_hotkeys "$(selected)" "Hotkeys"
key Return; key F7
check hotkey_recorded_in_table "$(wait_for 1 count '"F7"')" 1
# A sequence: two chords pressed within a second become one hotkey.
key Down; key Return; xdotool key --clearmodifiers ctrl+k ctrl+s
check hotkey_sequence_recorded "$(wait_for 1 count '"Ctrl-K Ctrl-S"')" 1
key Up
[ -d /out ] && import -window root /out/hotkeys.png
key Delete
check hotkey_removed "$(wait_for 0 count '"F7"')" 0
key Escape
# Plugins: Tabby's Installed list; Enter turns the selected module on or off.
key ctrl+comma
goto_section "Plugins"
check reached_plugins "$(selected)" "Plugins"
key Return
check module_toggle_from_plugins "$(wait_for 1 count '^\[modules\]')" 1
[ -d /out ] && import -window root /out/plugins.png
# Config file: the page shows the file and whether it parses.
goto_section "Config file"
check reached_config_file "$(selected)" "Config file"
check config_file_valid "$(wait_for ok config_check)" ok
[ -d /out ] && import -window root /out/config-file.png
cp "$CONFIG" $T/good.toml; echo 'version = = 1' >> "$CONFIG"; sleep 2; key Down
check config_editor_rejects_invalid_syntax "$(wait_for invalid config_check)" invalid
cp $T/good.toml "$CONFIG"
check config_editor_follows_the_file "$(wait_for ok config_check)" ok
# A long file: moving down inside the view never scrolls; past its last line, the view scrolls
# only enough to show the cursor at the bottom. config_view is first,last visible line,cursor.
{ echo 'version = 1'; for i in $(seq 1 150); do echo "# line $i"; done; } > "$CONFIG"; sleep 2
view() { sed -n 's/^config_view=//p' $T/dump.txt; }
view_first() { view | cut -d, -f1; }
view_cursor() { view | cut -d, -f3; }
key Return; key ctrl+Home; key Right; key Left
check config_editor_long_file_top "$(wait_for 0 view_cursor),$(view_first)" "0,0"
for _ in 1 2 3 4 5; do key Down; done; key Right; key Left
check config_editor_down_keeps_view "$(view_cursor),$(view_first)" "5,0"
for _ in $(seq 1 35); do xdotool key --clearmodifiers Down; sleep 0.05; done; sleep 0.5; key Right; key Left
V=$(view); IFS=, read -r FIRST LAST CURSOR <<< "$V"
check config_editor_scrolls_to_bottom "$([ "$CURSOR" = 40 ] && [ "$LAST" = 40 ] && [ "$FIRST" -gt 0 ] && echo yes || echo "no:$V")" yes
cp $T/good.toml "$CONFIG"
check config_editor_back_to_good "$(wait_for ok config_check)" ok
# Tabby's editor: Enter focuses it, the typed text replaces the file's, Ctrl+S is "Save and
# apply"; the window then uses the new opacity.
config_button() { sed -n 's/^config_button=//p' $T/dump.txt; }
applied_opacity() { sed -n 's/^opacity=//p' $T/dump.txt; }
key Return; key ctrl+a
# Each line is typed, then Return: xdotool types a newline as Linefeed, not Return.
for line in 'version = 1' '[appearance]' 'opacity = 0.8'; do xdotool type --delay 30 "$line"; key Return; done
check config_editor_valid_text "$(wait_for 'Save and apply' config_button)" 'Save and apply'
key ctrl+s
check config_editor_saves_file "$(wait_for 1 count '^opacity = 0.8')" 1
check config_editor_applies "$(wait_for 0.8 applied_opacity)" 0.8
[ -d /out ] && import -window root /out/config-editor.png
# A broken line: the button turns into "Invalid syntax" and saving leaves the file alone.
SAVED=$(md5sum < "$CONFIG")
key ctrl+End
xdotool type --delay 30 'opacity = = 2'; sleep 0.5
check config_editor_invalid_button "$(wait_for 'Invalid syntax' config_button)" 'Invalid syntax'
[ -d /out ] && import -window root /out/config-editor-invalid.png
key ctrl+s; sleep 2
check config_editor_refuses_invalid "$(md5sum < "$CONFIG")" "$SAVED"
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
