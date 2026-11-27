#!/bin/bash
# The custom UI theme editor with real X11 input (Settings > Window > Custom theme,
# "Customize…"): create a theme from Warm Paper, edit all eleven colors with the hex fields (an
# invalid value is refused) and one with the color picker, watch the window preview them, save,
# restart (the file is there and selected), rename, duplicate, delete with the in-app
# confirmation. Then the settings sidebar at narrow widths (Tabby's 222 px at every width) and
# the editor in Italian. Screenshots go to /out.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt DUSKTERM_NO_SHELL_INTEGRATION=1
export DUSKTERM_TEST_DUMP=$T/dump.txt DUSKTERM_TEST_LAYOUT=$T/layout.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > $T/o.xml; openbox --config-file $T/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.3; }
clear_field() { xdotool key --clearmodifiers --repeat 30 --delay 15 BackSpace; sleep 0.2; }
typed() { xdotool type --delay 30 "$1"; sleep 0.5; }
dump() { sed -n "s/^$1=//p" $T/dump.txt 2>/dev/null | head -1; }
selected() { for _ in 1 2 3 4 5; do v=$(dump selected); [ -n "$v" ] && break; sleep 0.2; done; echo "$v"; }
goto_section() {
  for _ in $(seq 1 30); do
    local before; before=$(selected)
    [ "$before" = "$1" ] && break
    xdotool key --clearmodifiers Tab
    for _ in $(seq 1 100); do now=$(selected); [ -n "$now" ] && [ "$now" != "$before" ] && break; sleep 0.05; done
  done
  sleep 0.8
}
shot() {
  eval "$(xdotool getwindowgeometry --shell "$W")"
  import -window root -crop "${WIDTH}x${HEIGHT}+$X+$Y" +repage "/out/$1.png"
}
pixels() { import -window root $T/px.png; convert $T/px.png -fill black +opaque "$1" -fill white -opaque "$1" -format '%[fx:int(mean*w*h)]' info: 2>/dev/null; }
# Clicks the middle of a probed container (DUSKTERM_TEST_LAYOUT: name x y width height padding).
click_probe() {
  local line=""
  for _ in $(seq 1 20); do line=$(grep "^$1#0 " $T/layout.txt | tail -1); [ -n "$line" ] && break; sleep 0.1; done
  [ -n "$line" ] || { echo "$1: no probe"; return 1; }
  read -r _ x y w h _ <<< "$line"
  xdotool mousemove --window "$W" $(( ${x%.*} + ${w%.*} / 2 )) $(( ${y%.*} + ${h%.*} / 2 )) click 1; sleep 0.6
}
start() {
  duskterm >>$T/app.log 2>&1 & APP=$!
  W=""; for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
  xdotool windowmove "$W" 0 0; xdotool windowfocus "$W"; sleep 2
}
stop() { kill $APP 2>/dev/null; wait $APP 2>/dev/null; sleep 0.5; }
open_editor() {
  key ctrl+comma; sleep 0.8
  goto_section Window
  key Down
  check "$1-row_is_custom_theme" "$(dump row)" "Custom theme"
  key Return; sleep 0.8
  check "$1-editor_open" "$(dump theme_editor)" open
}

printf 'version = 2\n[appearance]\ntheme = "Warm Paper"\n' > $DUSKTERM_CONFIG_DIR/config.toml
cp $DUSKTERM_CONFIG_DIR/config.toml $T/config-before.toml
start
open_editor create
check create-source "$(dump theme_source)" "Warm Paper"
check create-name "$(dump theme_name)" "Warm Paper copy"
check create-not_saved_yet "$(dump theme_editing)" ""
shot editor-01-open-from-warm-paper

# Name, then the eleven hex fields in the order of the owner's table, then violet.
clear_field; typed "Forest Night"
check name_typed "$(dump theme_name)" "Forest Night"
COLORS=('#102a1e' '#1b3a2b' '#7fd1a0' '#e0c060' '#e0eee6' '#6ee7b7' '#fcd34d' '#f87171' '#7dd3fc' '#9db8a9' '#c4b5fd')
for i in "${!COLORS[@]}"; do
  key Tab; clear_field
  if [ "$i" = 3 ]; then
    # Accent: an invalid value is refused and marked; the last valid color stays.
    typed "#12345G"
    check invalid_hex_marked "$(dump theme_invalid)" 3
    check invalid_hex_refused "$(dump theme_colors | cut -d, -f4)" "#588157"
    shot editor-02-invalid-hex
    key ctrl+s
    check invalid_hex_blocks_save "$(dump theme_error)" "Fix the invalid colors first"
    clear_field
  fi
  typed "${COLORS[$i]}"
  check "color_$i" "$(dump theme_colors | cut -d, -f$((i + 1)))" "${COLORS[$i]}"
done
check no_invalid_left "$(dump theme_invalid)" ""
# Live preview: the settings page behind the panel takes the draft's background.
sleep 0.8
BG=$(pixels '#102a1e'); [ "${BG:-0}" -gt 20000 ]; check preview_background_shown "$?" 0
shot editor-03-all-colors-live-preview

# The tab color picker on Background: type a value in its hex field, Enter applies it.
click_probe theme-swatch
check picker_open "$(dump theme_picker)" 0
typed "#204030"; shot editor-04-color-picker
key Return; sleep 0.5
check picker_applied "$(dump theme_colors | cut -d, -f1)" "#204030"
check picker_closed "$(dump theme_picker)" ""

# Save: a valid version 1 file, selected in config.toml, nothing else of it changed.
key ctrl+s; sleep 1
F=$DUSKTERM_CONFIG_DIR/themes/forest-night.toml
[ -f $F ]; check saved_file_exists "$?" 0
grep -qx 'version = 1' $F; check saved_version_1 "$?" 0
grep -qx 'name = "Forest Night"' $F; check saved_name "$?" 0
grep -qx 'background = "#204030"' $F; check saved_background "$?" 0
grep -qx 'accent = "#E0C060"' $F; check saved_accent "$?" 0
grep -qx 'base = "dark"' $F; check saved_base "$?" 0
check saved_editing "$(dump theme_editing)" "Forest Night"
check saved_selected "$(dump ui_theme)" "Forest Night"
grep -q 'Theme file' $T/dump.txt; check saved_file_loads "$?" 1
# The image has no diff: lines only in one of the two files.
GONE=$(grep -vxF -f $DUSKTERM_CONFIG_DIR/config.toml $T/config-before.toml)
NEW=$(grep -vxF -f $T/config-before.toml $DUSKTERM_CONFIG_DIR/config.toml)
# Saving any setting writes the store's known keys with their defaults (as the Theme dropdown
# does); of the values the file had, only the theme changes, and no color goes into it.
check config_only_theme_replaced "$GONE" 'theme = "Warm Paper"'
echo "$NEW" | grep -qx 'theme = "Forest Night"'; check config_selects_theme "$?" 0
echo "$NEW" | grep -q '#[0-9A-Fa-f]\{6\}'; check config_has_no_theme_colors "$?" 1
shot editor-05-saved
cp $F /out/forest-night.toml
key Escape; sleep 0.5
check editor_closed "$(dump theme_editor)" ""

# Reload: a new start reads the file and shows it.
stop; : > $T/dump.txt
start
sleep 1
PX=$(pixels '#204030'); [ "${PX:-0}" -gt 2000 ]; check reload_theme_applied "$?" 0
shot editor-06-after-restart
open_editor reload
check reload_editing_saved_theme "$(dump theme_editing)" "Forest Night"
check reload_colors "$(dump theme_colors | cut -d, -f1,4)" "#204030,#e0c060"

# Rename: the file follows the name, and so does config.toml.
clear_field; typed "Forest Day"; key ctrl+s; sleep 1
[ ! -f $F ] && [ -f $DUSKTERM_CONFIG_DIR/themes/forest-day.toml ]; check rename_replaced_file "$?" 0
check rename_selected "$(dump ui_theme)" "Forest Day"
grep -qx 'theme = "Forest Day"' $DUSKTERM_CONFIG_DIR/config.toml; check rename_saved_in_config "$?" 0
shot editor-07-renamed

# Duplicate, save the copy, then delete it after the in-app confirmation.
click_probe theme-duplicate
check duplicate_name "$(dump theme_name)" "Forest Day copy"
check duplicate_unsaved "$(dump theme_editing)" ""
key ctrl+s; sleep 1
[ -f $DUSKTERM_CONFIG_DIR/themes/forest-day-copy.toml ]; check duplicate_saved "$?" 0
click_probe theme-delete
check delete_asks_in_app "$(dump message)" open
shot editor-08-delete-confirmation
key Left; key Return; sleep 1
[ ! -f $DUSKTERM_CONFIG_DIR/themes/forest-day-copy.toml ]; check delete_removed_file "$?" 0
[ -f $DUSKTERM_CONFIG_DIR/themes/forest-day.toml ]; check delete_kept_other "$?" 0
check delete_closed_editor "$(dump theme_editor)" ""
check delete_selection_back_to_default "$(dump ui_theme)" "Dusk Term"
shot editor-09-after-delete

# A built-in theme is never edited in place: Start from Charcoal makes a copy.
key Return; sleep 0.8
# Start from lists the current look, then Dusk Term (shown now), Dusk Raccoon, Light Raccoon,
# Charcoal.
key shift+Tab; for _ in 1 2 3; do key Right; done
check builtin_source "$(dump theme_source)" "Charcoal"
check builtin_is_a_copy "$(dump theme_name),$(dump theme_editing)" "Charcoal copy,"
key Escape; key Escape; sleep 0.3

# The sidebar at narrow widths: Tabby keeps 222 px.
key ctrl+comma; sleep 0.5
for size in 640x400 400x300; do
  xdotool windowsize "$W" ${size%x*} ${size#*x}; sleep 1.5
  SW=$(grep '^settings-sidebar#0 ' $T/layout.txt | tail -1 | cut -d' ' -f4)
  check "sidebar_width_$size" "${SW%.*}" 222
  shot "sidebar-$size"
done
xdotool windowsize "$W" 1100 750; sleep 1
stop

# Italian.
printf 'version = 2\n[general]\nlanguage = "it-IT"\n[appearance]\ntheme = "Forest Day"\n' > $DUSKTERM_CONFIG_DIR/config.toml
: > $T/dump.txt
start
key ctrl+comma; sleep 0.8
goto_section Window
key Down; key Return; sleep 0.8
check italian_editor_open "$(dump theme_editor)" open
shot editor-10-italian
stop
check app_did_not_panic "$(grep -c panicked $T/app.log)" 0
exit $FAILED
