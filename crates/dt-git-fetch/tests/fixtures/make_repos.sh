#!/bin/sh
# Builds the bare fixture repositories for the dt-git-fetch tests in "$1/repos".
# Test-only: the product never runs git for HTTPS fetches.
set -eu

out=$1
rm -rf "$out"
mkdir -p "$out/repos" "$out/work"

# A fixed identity and dates, and no user or system configuration.
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null HOME="$out"
export GIT_AUTHOR_NAME=Fixture GIT_AUTHOR_EMAIL=fixture@example.invalid
export GIT_COMMITTER_NAME=Fixture GIT_COMMITTER_EMAIL=fixture@example.invalid
export GIT_AUTHOR_DATE='2026-01-01T00:00:00Z' GIT_COMMITTER_DATE='2026-01-01T00:00:00Z'

commit() {
    git add -A
    git commit -q -m "$1"
}

# plugin: tags 0.1.0 (light) and 0.2.0 (annotated), a non-version tag, and commits after them.
work="$out/work/plugin"
mkdir -p "$work/build"
cd "$work"
git init -q -b main
printf 'name = "hello"\nversion = "0.1.0"\n' > plugin.toml
printf '\0asm\1\0\0\0first' > build/hello.wasm
commit one
git tag 0.1.0
printf 'name = "hello"\nversion = "0.2.0"\n' > plugin.toml
# Some binary bytes, including a NUL and a high byte, so the blob is not plain text.
head -c 3000 /dev/zero | tr '\0' 'w' > build/hello.wasm
printf '\0\377asm' >> build/hello.wasm
mkdir -p docs
printf 'notes\n' > docs/readme.txt
ln -s ../plugin.toml docs/link
commit two
git tag -a 0.2.0 -m 'release 0.2.0'
git tag nightly
git tag 0.10.0-rc1
printf 'name = "hello"\nversion = "0.3.0-dev"\n' > plugin.toml
commit three
git checkout -q -b feature
printf 'feature branch\n' > feature.txt
commit four
git checkout -q main
# A large incompressible file, for the size limit.
head -c 200000 /dev/urandom > big.bin
commit five
git clone -q --bare "$work" "$out/repos/plugin.git"

# untagged: no version tag, so the latest tag falls back to HEAD.
work="$out/work/untagged"
mkdir -p "$work"
cd "$work"
git init -q -b main
printf 'name = "untagged"\n' > plugin.toml
commit one
git tag nightly
printf 'name = "untagged"\nversion = "2"\n' > plugin.toml
commit two
git clone -q --bare "$work" "$out/repos/untagged.git"

# delta: many similar files in one commit and deep delta chains on disk.
work="$out/work/delta"
mkdir -p "$work"
cd "$work"
git init -q -b main
i=0
while [ $i -lt 40 ]; do
    printf 'line %s of a long shared text that compresses into deltas\n' $(seq 1 200) > "base.txt"
    printf 'change %s\n' "$i" >> base.txt
    mkdir -p "dir$((i % 4))"
    cp base.txt "dir$((i % 4))/file$i.txt"
    i=$((i + 1))
done
printf 'name = "delta"\nversion = "1.0.0"\n' > plugin.toml
commit one
git tag v1.0.0
git clone -q --bare "$work" "$out/repos/delta.git"
cd "$out/repos/delta.git"
git repack -q -adf --depth=50 --window=250
