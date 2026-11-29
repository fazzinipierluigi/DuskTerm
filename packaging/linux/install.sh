#!/bin/sh
# DuskTerm installer for Linux.
#
#   curl -fsSL https://github.com/fazzinipierluigi/DuskTerm/releases/latest/download/install.sh | sh
#   wget -qO- https://github.com/fazzinipierluigi/DuskTerm/releases/latest/download/install.sh | sh
#
# It downloads the release archive for this machine, checks its SHA-256 against the release's
# SHA256SUMS, and installs the binary, the desktop entry and the icons. As root, or through
# sudo when it works, it installs for every user under /usr/local; otherwise it installs for
# the current user under ~/.local.
#
# Options (after `sh -s --` when piped):
#   --user       install for the current user only, without asking for sudo
#   --system     install under /usr/local, and fail if root privileges are not available
#   --uninstall  remove what this script installed, in both places
#   --canary     install the newest release, pre-releases included (the canary channel)
#
# Environment:
#   DUSKTERM_VERSION   a release such as 0.1.0 instead of the latest one
#   DUSKTERM_BASE_URL  where the release files are (a mirror, or a local test server)

set -eu

REPO="fazzinipierluigi/DuskTerm"
APP="duskterm"
ICON_SIZES="16x16 32x32 48x48 64x64 128x128 256x256 512x512"

say() { printf '%s\n' "duskterm-install: $*"; }
fail() { printf '%s\n' "duskterm-install: error: $*" >&2; exit 1; }

mode=auto
action=install
channel=stable
for arg in "$@"; do
    case "$arg" in
        --user) mode=user ;;
        --system) mode=system ;;
        --uninstall) action=uninstall ;;
        --canary) channel=canary ;;
        -h|--help)
            echo "usage: install.sh [--user | --system] [--canary] [--uninstall]"
            echo "  env DUSKTERM_VERSION=X.Y.Z picks a release, DUSKTERM_BASE_URL a mirror"
            exit 0 ;;
        *) fail "unknown option: $arg" ;;
    esac
done

[ "$(uname -s)" = Linux ] || fail "this installer is for Linux; see the README for macOS and Windows"

# Root privileges: `run_root` runs a command as root, or is empty when they are unavailable.
run_root=""
if [ "$(id -u)" -eq 0 ]; then
    run_root="env"
elif [ "$mode" != user ] && command -v sudo >/dev/null 2>&1; then
    say "asking for root privileges to install for every user (Ctrl+C, then --user, to skip)"
    # sudo reads the password from the terminal, which works when the script itself is piped.
    if sudo -v 2>/dev/null </dev/tty || sudo -v 2>/dev/null; then
        run_root="sudo"
    fi
fi
if [ "$mode" = system ] && [ -z "$run_root" ]; then
    fail "root privileges are not available; run without --system to install for this user"
fi

home_data="${XDG_DATA_HOME:-$HOME/.local/share}"
if [ "$mode" != user ] && [ -n "$run_root" ]; then
    scope=system
    bin_dir=/usr/local/bin
    data_dir=/usr/local/share
    as() { $run_root "$@"; }
else
    scope=user
    bin_dir="$HOME/.local/bin"
    data_dir="$home_data"
    as() { "$@"; }
fi

refresh_caches() {
    # Optional: desktops pick up new entries and icons without them too, a little later.
    if command -v update-desktop-database >/dev/null 2>&1; then
        as update-desktop-database -q "$1/applications" 2>/dev/null || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        as gtk-update-icon-cache -q -t -f "$1/icons/hicolor" 2>/dev/null || true
    fi
}

remove_from() {
    # $1 = bin dir, $2 = data dir, $3 = how to run commands there
    for file in "$1/$APP" "$2/applications/$APP.desktop"; do
        [ -e "$file" ] && $3 rm -f "$file" && say "removed $file"
    done
    for size in $ICON_SIZES; do
        file="$2/icons/hicolor/$size/apps/$APP.png"
        [ -e "$file" ] && $3 rm -f "$file"
    done
    return 0
}

if [ "$action" = uninstall ]; then
    if [ "$mode" != system ]; then
        remove_from "$HOME/.local/bin" "$home_data" env
        as() { "$@"; }
        refresh_caches "$home_data"
    fi
    if [ "$mode" != user ] && { [ -e "/usr/local/bin/$APP" ] \
        || [ -e "/usr/local/share/applications/$APP.desktop" ]; }; then
        [ -n "$run_root" ] || fail "the system-wide install needs root privileges to remove"
        remove_from /usr/local/bin /usr/local/share "$run_root"
        as() { $run_root "$@"; }
        refresh_caches /usr/local/share
    fi
    say "DuskTerm is uninstalled; your settings in ~/.config/duskterm are kept"
    exit 0
fi

case "$(uname -m)" in
    x86_64|amd64) asset=linux-x86_64 ;;
    aarch64|arm64) asset=linux-aarch64 ;;
    *) fail "no DuskTerm build for $(uname -m)" ;;
esac

if [ -n "${DUSKTERM_BASE_URL:-}" ]; then
    base="$DUSKTERM_BASE_URL"
elif [ -n "${DUSKTERM_VERSION:-}" ]; then
    base="https://github.com/$REPO/releases/download/$DUSKTERM_VERSION"
elif [ "$channel" = canary ]; then
    # The rolling `canary` release carries the newest release's archives and SHA256SUMS.
    base="https://github.com/$REPO/releases/download/canary"
else
    base="https://github.com/$REPO/releases/latest/download"
fi

if command -v curl >/dev/null 2>&1; then
    fetch() { curl -fsSL --proto '=https,http' -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
    fetch() { wget -q -O "$2" "$1"; }
else
    fail "curl or wget is needed"
fi
if command -v sha256sum >/dev/null 2>&1; then
    sha256() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
    sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
    fail "sha256sum or shasum is needed to check the download"
fi
command -v tar >/dev/null 2>&1 || fail "tar is needed"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
trap 'exit 1' INT TERM
archive="$APP-$asset.tar.gz"

say "downloading $base/$archive"
fetch "$base/$archive" "$tmp/$archive" || fail "download failed: $base/$archive"
fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" || fail "download failed: $base/SHA256SUMS"
expected=$(awk -v name="$archive" '$2 == name || $2 == "*" name { print $1; exit }' "$tmp/SHA256SUMS")
[ -n "$expected" ] || fail "SHA256SUMS has no entry for $archive"
[ "$(sha256 "$tmp/$archive")" = "$expected" ] || fail "SHA-256 mismatch for $archive"
say "checksum verified"

mkdir "$tmp/pkg"
tar -xzf "$tmp/$archive" -C "$tmp/pkg"
[ -f "$tmp/pkg/$APP" ] || fail "the archive has no $APP binary"

as mkdir -p "$bin_dir" "$data_dir/applications"
as install -m 755 "$tmp/pkg/$APP" "$bin_dir/$APP"
# The entry starts the binary by its full path: ~/.local/bin is not on every desktop's PATH.
sed "s|^Exec=.*|Exec=$bin_dir/$APP|" "$tmp/pkg/$APP.desktop" > "$tmp/$APP.desktop"
as install -m 644 "$tmp/$APP.desktop" "$data_dir/applications/$APP.desktop"
for size in $ICON_SIZES; do
    icon="$tmp/pkg/icons/hicolor/$size/apps/$APP.png"
    [ -f "$icon" ] || continue
    as mkdir -p "$data_dir/icons/hicolor/$size/apps"
    as install -m 644 "$icon" "$data_dir/icons/hicolor/$size/apps/$APP.png"
done
refresh_caches "$data_dir"

say "installed $bin_dir/$APP ($scope install)"
if [ "$scope" = system ] && [ -e "$HOME/.local/bin/$APP" ]; then
    say "note: an older per-user install in ~/.local/bin may shadow it; remove it with --uninstall --user"
fi
case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) say "note: $bin_dir is not on your PATH; the desktop entry works anyway" ;;
esac
if command -v ldd >/dev/null 2>&1; then
    missing=$(ldd "$bin_dir/$APP" 2>/dev/null | awk '/not found/ { print $1 }' | tr '\n' ' ')
    [ -z "$missing" ] || say "warning: missing system libraries: $missing"
fi
if [ "$scope" = system ]; then
    say "in-app updates need write access to $bin_dir: run this script again to update"
fi
say "start DuskTerm from your applications menu, or run: $APP"
