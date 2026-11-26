#!/bin/bash
# Tabby import from the settings page with real X11 input: preview, then Import, then the
# passwords step moves Tabby's vault into a new DuskTerm vault.
# The vault fixture uses throwaway test passphrases, never real secrets.
T=/tmp
export DISPLAY=:99 LANG=C.UTF-8 HOME=/root SHELL=/bin/bash XDG_RUNTIME_DIR=$T/run
export DT_PROBE_WINDOW=1100x750 DUSKTERM_CONFIG_DIR=$T/dt-import DUSKTERM_NO_SHELL_INTEGRATION=1 DUSKTERM_TEST_DUMP=$T/dump.txt
mkdir -p "$XDG_RUNTIME_DIR" "$DUSKTERM_CONFIG_DIR" /root/.config/tabby; chmod 700 "$XDG_RUNTIME_DIR"
cat > /root/.config/tabby/config.yaml <<'YAML'
version: 8
language: it-IT
terminal:
  fontSize: 16
  colorScheme:
    name: Hacker
  customColorSchemes:
    - name: Hacker
      foreground: '#1DD361'
      background: '#000000'
      cursor: '#FFFFFF'
      colors: ['#000000', '#F81118', '#2DC55E', '#ECBA0F', '#2A84D2', '#4E5AB7', '#1081D6', '#D6DBE5', '#1F1F1F', '#DE352E', '#1DD361', '#F3BD09', '#1081D6', '#5350B9', '#0F7DDB', '#FFFFFF']
ssh:
  knownHosts:
    - { host: lab.test, port: 22, type: ecdsa-sha2-nistp256, digest: '3BsffUIFkZiA3hz5w1WzNjS98Tl3hL9JAmcvhYeYt4Y=' }
profiles:
  - id: lab
    type: ssh
    name: Lab server
    options:
      host: lab.test
      user: dusk
      forwardedPorts:
        - { type: Local, host: 127.0.0.1, port: 8080, targetAddress: db, targetPort: 5432, description: db }
vault:
  version: 1
  contents: S54uF+DlPQXvuitAc0s/Baac7/umIXGI6UsAAYmlDKgZ9PmRu/TxOB9rpXoAE2xNOa03Ai3Gd+pIaoR6ANKcZz9Iux+J0v0mKb+oKg4CNQpGtotNuysxFVi2kdLPrBq7fSZ+9gFxpazmBzajdcLfYU/+Uz1Cv9eFFl1DT6uDgRQ=
  keySalt: '0505050505050505'
  iv: '06060606060606060606060606060606'
YAML
Xvfb :99 -screen 0 1200x900x24 >/dev/null 2>&1 & sleep 1
echo '<openbox_config xmlns="http://openbox.org/3.4/rc"/>' > /tmp/o.xml; openbox --config-file /tmp/o.xml >/dev/null 2>&1 & sleep 1
CONFIG=$DUSKTERM_CONFIG_DIR/config.toml
FAILED=0
check() { if [ "$2" = "$3" ]; then echo "$1: ok"; else echo "$1: FAIL (got '$2', want '$3')"; FAILED=1; fi; }
key() { xdotool key --clearmodifiers "$1"; sleep 0.4; }
printf 'version = 1\n' > "$CONFIG"
duskterm >$T/app.log 2>&1 & APP=$!
for _ in $(seq 1 100); do W=$(xdotool search --onlyvisible --class duskterm 2>/dev/null | head -1); [ -n "$W" ] && break; sleep 0.1; done
xdotool windowfocus "$W"; sleep 1
key ctrl+comma
for _ in 1 2 3 4 5 6; do [ "$(sed -n 's/^row=//p' $T/dump.txt)" = "Import from Tabby" ] && break; key Down; done
check reached_import_row "$(sed -n 's/^row=//p' $T/dump.txt)" "Import from Tabby"
key Return; sleep 1
[ -d /out ] && import -window root /out/import-preview.png
key Return; sleep 1.5
check profile_imported "$(grep -c 'name = "Lab server"' "$CONFIG")" 1
check forward_imported "$(grep -c 'target_address = "db"' "$CONFIG")" 1
check language_imported "$(grep -c 'language = "it-IT"' "$CONFIG")" 1
check backup_written "$(ls $DUSKTERM_CONFIG_DIR | grep -c pre-tabby-import)" 1
check custom_scheme_imported "$(grep -c 'name = "Hacker"' "$CONFIG")" 1
check custom_scheme_selected "$(grep -c '^color_scheme = "Hacker"' "$CONFIG")" 1
check known_host_trusted "$(grep -c 'lab.test:22 SHA256:3BsffUIFkZiA3hz5w1WzNjS98Tl3hL9JAmcvhYeYt4Y' "$DUSKTERM_CONFIG_DIR/known_hosts")" 1
check tabby_untouched "$(grep -c 'Lab server' /root/.config/tabby/config.yaml)" 1
# Passwords step: "Import the Tabby vault" is selected. Without a DuskTerm vault it asks for a
# new master passphrase first, then for Tabby's.
[ -d /out ] && import -window root /out/import-passwords.png
key Return; sleep 0.5
xdotool type --delay 20 'flow dusk phrase'; key Return
for _ in $(seq 1 100); do [ -f $DUSKTERM_CONFIG_DIR/vault.bin ] && break; sleep 0.2; done
sleep 1
xdotool type --delay 20 'flow tabby phrase'; key Return
ENTRIES=
for _ in $(seq 1 50); do
  ENTRIES=$(printf 'flow dusk phrase\n' | duskterm vault list 2>/dev/null)
  echo "$ENTRIES" | grep -q 'ssh/dusk@lab.test:22' && break; sleep 0.3
done
[ -d /out ] && import -window root /out/import-vault-report.png
check vault_secret_moved "$(echo "$ENTRIES" | grep -c '^ssh/dusk@lab.test:22$')" 1
check vault_list_names_only "$(echo "$ENTRIES" | grep -c 'flow-test-secret')" 0
check secret_not_in_config "$(grep -c 'flow-test-secret' "$CONFIG")" 0
[ "$FAILED" -ne 0 ] && { cat $T/dump.txt; tail -5 $T/app.log; }
kill $APP 2>/dev/null
exit $FAILED
