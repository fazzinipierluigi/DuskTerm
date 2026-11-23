#!/bin/bash
# Drives the real binary with real key events on Xvfb and software Vulkan.
# Usage: docker run --rm -v <binary>:/usr/local/bin/duskterm:ro -v <script>:/smoke.sh:ro -v <out>:/out archlinux:latest bash /smoke.sh
set -u
pacman -Syu --noconfirm --needed xorg-server-xvfb xdotool imagemagick openbox vim less htop tmux vulkan-swrast vulkan-icd-loader \
    libxkbcommon-x11 libxcb xcb-util-cursor fontconfig ttf-dejavu noto-fonts-cjk noto-fonts-emoji wayland >/out/pacman.log 2>&1 || { echo "pacman failed"; exit 2; }
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=/tmp/run
mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"; unset WAYLAND_DISPLAY
Xvfb :99 -screen 0 1280x800x24 >/out/xvfb.log 2>&1 &
sleep 1; openbox >/dev/null 2>&1 &
sleep 1
duskterm >/out/duskterm.log 2>&1 &
APP=$!
START=$(date +%s%N); for _ in $(seq 1 600); do WID=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "${WID:-}" ] && break; sleep 0.1; done
[ -n "${WID:-}" ] || { echo "window: FAIL"; cat /out/duskterm.log; exit 1; }
echo "window: ok after $(( ($(date +%s%N)-START)/1000000 )) ms"
xdotool windowactivate --sync "$WID" 2>/dev/null; xdotool windowfocus "$WID"; sleep 1.5
send() { xdotool type --delay 12 -- "$1"; xdotool key Return; sleep "${2:-0.5}"; }
check() { if grep -q "$3" "$2" 2>/dev/null; then echo "$1: ok"; else echo "$1: FAIL"; FAILED=1; fi; }
FAILED=0
send 'echo shell-ok > /tmp/r-shell'
check shell /tmp/r-shell shell-ok
send 'seq 1 300; echo "wide 界 emoji 🦝 icons  ->  != ==" ' 0.6
import -window root /out/shell.png
cat > /tmp/glyphs.sh <<'G'
clear
printf 'icons: \uf0e7 \ue0b0 \uf07b \ue725 \uf489 \ue7a8|\n'
printf 'ligatures: -> => != == <= >= && || :: ++\n'
printf 'wide: \u754c\u8a9e|emoji: \U0001F99D\U0001F306|accent: e\u0301 n\u0303|\n'
printf '\033[1mbold\033[0m \033[3mitalic\033[0m \033[4munder\033[0m \033[9mstrike\033[0m \033[7minverse\033[0m \033[38;2;245;178;92mtruecolor\033[0m\n'
for c in 1 2 3 4 5 6 7; do printf '\033[3%sm color%s \033[0m' "$c" "$c"; done; printf '\n'
G
send 'bash /tmp/glyphs.sh' 0.8
import -window root -crop 760x190+0+20 +repage -resize 200% /out/glyphs.png
send 'vim /tmp/r-vim' 1
xdotool key i; xdotool type --delay 12 -- 'vim works'; xdotool key Escape; sleep 0.2
import -window root /out/vim.png
send ':wq' 0.6
check vim /tmp/r-vim 'vim works'
send 'seq 1 200 | less' 0.6
xdotool key space; sleep 0.2; xdotool key q; sleep 0.3
send 'echo less-ok > /tmp/r-less'
check less /tmp/r-less less-ok
send 'htop' 1.2
import -window root /out/htop.png
xdotool key q; sleep 0.4
send 'echo htop-ok > /tmp/r-htop'
check htop /tmp/r-htop htop-ok
send 'tmux new -s smoke' 1
send 'echo tmux-ok > /tmp/r-tmux' 0.4
import -window root /out/tmux.png
send 'exit' 0.7
check tmux /tmp/r-tmux tmux-ok
send 'echo after-tmux > /tmp/r-after'
check after_tmux /tmp/r-after after-tmux
if kill -0 "$APP" 2>/dev/null; then echo "alive: ok"; else echo "alive: FAIL"; FAILED=1; fi
send 'exit 5' 0.8
import -window root /out/exit.png
if kill -0 "$APP" 2>/dev/null; then echo "exit_banner_window_alive: ok"; else echo "exit_banner_window_alive: FAIL"; FAILED=1; fi
xdotool key Return; sleep 0.6
if kill -0 "$APP" 2>/dev/null; then echo "enter_closes: FAIL"; FAILED=1; kill "$APP"; else echo "enter_closes: ok"; fi
grep -i -E 'panic|error' /out/duskterm.log | head -5
exit "$FAILED"
