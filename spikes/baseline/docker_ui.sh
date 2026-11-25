#!/bin/bash
# Docker module with real X11 input, against a fake `docker` that lists one container and logs
# the exec it receives.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-docker DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_TABS=$T/tabs.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR" $T/bin; chmod 700 "$XDG_RUNTIME_DIR"
cat > $T/bin/docker <<'SH'
#!/bin/sh
case "$1" in
  ps) printf 'a1b2c3\tweb-app\tnginx:1.27\n' ;;
  exec) echo "$@" > /tmp/docker-exec.log; exec sh ;;
esac
SH
chmod +x $T/bin/docker; export PATH=$T/bin:$PATH
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
printf 'version = 1\n[modules]\ndocker = true\n' > $DUSKTERM_CONFIG_DIR/config.toml
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 1
key ctrl+shift+p; xdotool type --delay 20 'Docker: Open'; sleep 0.3; key Return; sleep 1
[ -d /out ] && import -window root /out/docker-pick.png
key Return; sleep 1.5
check container_tab_opened "$(cat $T/tabs.txt 2>/dev/null)" 2
check exec_into_container "$(cut -d' ' -f1-3 /tmp/docker-exec.log 2>/dev/null)" "exec -it a1b2c3"
[ "$FAILED" -ne 0 ] && tail -5 $T/app.log
kill $APP 2>/dev/null
exit $FAILED
