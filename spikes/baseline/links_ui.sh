#!/bin/bash
# Clickable links with real X11 input: a plain click on a URL opens it (Tabby's default), and
# with "Require a key to click links" set to Ctrl, a plain click does not.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-links DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_OPEN_URL=$T/opened.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
start() {
  printf 'version = 1\n[terminal]\nlink_modifier = "%s"\n' "$1" > $DUSKTERM_CONFIG_DIR/config.toml
  duskterm >$T/app.log 2>&1 & APP=$!
  for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
  xdotool windowfocus "$W"; sleep 1
  # The URL starts at the left edge of the second line, after `clear`.
  xdotool type --delay 20 'clear; printf "https://dusk.invalid/page\n"'; xdotool key Return; sleep 1
}
click_url() { xdotool mousemove --window "$W" 60 50 click 1; sleep 0.8; }
start none
rm -f $T/opened.txt; click_url
check plain_click_opens_url "$(cat $T/opened.txt 2>/dev/null)" "https://dusk.invalid/page"
kill $APP; sleep 0.5
start ctrl
rm -f $T/opened.txt; click_url
check modifier_required "$(cat $T/opened.txt 2>/dev/null)" ""
xdotool keydown ctrl; click_url; xdotool keyup ctrl
check ctrl_click_opens_url "$(cat $T/opened.txt 2>/dev/null)" "https://dusk.invalid/page"
[ -d /out ] && import -window root /out/links.png
[ "$FAILED" -ne 0 ] && tail -5 $T/app.log
kill $APP 2>/dev/null
exit $FAILED
