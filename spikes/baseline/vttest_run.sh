#!/bin/bash
# Drives vttest menus 1 and 2 with real keys and saves one screenshot per screen.
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root XDG_RUNTIME_DIR=/tmp/run DT_PROBE_WINDOW=772x640
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
Xvfb :99 -screen 0 1000x800x24 >/dev/null 2>&1 & sleep 1; openbox >/dev/null 2>&1 & sleep 1
duskterm -e sh -c 'stty size > /out/size.txt; exec vttest' >/out/app.log 2>&1 &
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowactivate --sync "$W"; sleep 1.2
shot() { import -window "$W" "/out/$1.png"; }
shot menu
xdotool type 1; xdotool key Return; sleep 0.7
for i in 1 2 3 4 5 6; do shot "m1-$i"; xdotool key Return; sleep 0.6; done
shot after1
xdotool type 2; xdotool key Return; sleep 0.7
for i in 1 2 3 4 5 6 7 8 9; do shot "m2-$i"; xdotool key Return; sleep 0.6; done
shot after2
cd /out && montage menu.png m1-[1-6].png after1.png -tile 4x2 -geometry 480x400+2+2 -background '#333' menu1.png
montage m2-[1-9].png after2.png -tile 4x3 -geometry 400x340+2+2 -background '#333' menu2.png
