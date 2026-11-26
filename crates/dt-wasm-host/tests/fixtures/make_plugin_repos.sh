#!/bin/sh
# Builds the bare plugin repositories for the install tests in "$1/repos", from the example
# component "$2". Test-only: the product never runs git for HTTPS installs.
set -eu

out=$1
wasm=$2
rm -rf "$out"
mkdir -p "$out/repos" "$out/work"

# A fixed identity and dates, and no user or system configuration.
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null HOME="$out"
export GIT_AUTHOR_NAME=Fixture GIT_AUTHOR_EMAIL=fixture@example.invalid
export GIT_COMMITTER_NAME=Fixture GIT_COMMITTER_EMAIL=fixture@example.invalid
export GIT_AUTHOR_DATE='2026-01-01T00:00:00Z' GIT_COMMITTER_DATE='2026-01-01T00:00:00Z'

# repo NAME: starts a work tree for NAME; publish NAME: makes the bare copy.
repo() {
    work="$out/work/$1"
    mkdir -p "$work"
    cd "$work"
    git init -q -b main
}
publish() {
    git add -A
    git commit -q -m "$2"
    git tag "$3"
    git clone -q --bare "$out/work/$1" "$out/repos/$1.git"
}

# hello: the example plugin with every key, its component under dist/. Tag 0.1.0 asks for one
# permission; tag 0.2.0 also asks for terminal-input (the update tests).
repo hello
mkdir -p dist
cp "$wasm" dist/hello.wasm
manifest() {
    cat > plugin.toml <<EOF
id = "hello"
name = "Hello"
version = "$1"
api = 1
entry = "dist/hello.wasm"
description = "Example plugin"
permissions = [$2]
homepage = "https://example.invalid/hello"
EOF
}
manifest 0.1.0 '"terminal-output"'
git add -A
git commit -q -m one
git tag 0.1.0
manifest 0.2.0 '"terminal-input", "terminal-output"'
publish hello two 0.2.0

# badmanifest: plugin.toml is not TOML.
repo badmanifest
printf 'id = "bad\nthis is = = not toml\n' > plugin.toml
cp "$wasm" plugin.wasm
publish badmanifest one 0.1.0

# nowasm: a valid manifest whose entry is missing.
repo nowasm
printf 'name = "nowasm"\nversion = "0.1.0"\n' > plugin.toml
printf 'readme\n' > README
publish nowasm one 0.1.0

# badcomponent: the entry is a core WebAssembly module, not a component.
repo badcomponent
printf 'name = "badcomponent"\nversion = "0.1.0"\n' > plugin.toml
printf '\0asm\1\0\0\0' > plugin.wasm
publish badcomponent one 0.1.0

# escape: the entry points outside the plugin directory.
repo escape
printf 'name = "escape"\nversion = "0.1.0"\nentry = "../x.wasm"\n' > plugin.toml
cp "$wasm" plugin.wasm
publish escape one 0.1.0
