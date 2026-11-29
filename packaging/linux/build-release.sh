#!/bin/bash
# Builds the Linux release binary on AlmaLinux 8, so it needs glibc 2.28 at most and runs on
# RHEL 8, Debian 10, Ubuntu 20.04 and newer. A binary built on a newer system asks for that
# system's glibc. Run from the repository root:
#
#   docker run --rm -v "$PWD:/src" -w /src almalinux:8.10 bash packaging/linux/build-release.sh
#
# The binary lands in target/release/duskterm.
set -euo pipefail

MAX_GLIBC=2.28

dnf -q -y install dnf-plugins-core
dnf -q config-manager --set-enabled powertools
dnf -q -y install gcc gcc-c++ clang cmake make pkgconf-pkg-config binutils fontconfig-devel \
    freetype-devel libxkbcommon-devel libxkbcommon-x11-devel libxcb-devel wayland-devel perl git

# The toolchain of rust-toolchain.toml.
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal \
    --default-toolchain none
# shellcheck source=/dev/null
. "$HOME/.cargo/env"
cargo build --release --locked -p duskterm

needed=$(objdump -T target/release/duskterm | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' \
    | sort -uV | tail -1)
if [ "$(printf '%s\n%s\n' "$needed" "$MAX_GLIBC" | sort -V | tail -1)" != "$MAX_GLIBC" ]; then
    echo "target/release/duskterm needs glibc $needed, more than $MAX_GLIBC" >&2
    exit 1
fi
echo "target/release/duskterm needs glibc $needed at most"
