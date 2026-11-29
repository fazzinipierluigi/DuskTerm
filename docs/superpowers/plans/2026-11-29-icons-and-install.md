# Application icon on every platform and install instructions Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** DuskTerm shows its own icon on Windows, macOS and Linux, and the README explains how to install it on the three platforms, before the 0.1.0 tag.

**Owner decisions (2026-11-29):** Windows embeds the icon in the exe; macOS ships a `DuskTerm.app` bundle; Linux gets an install script called through `curl` or `wget` from the README. The script downloads and installs DuskTerm; with root privileges (asked through `sudo` when not root) it installs system-wide, otherwise the desktop entry and icons go to `~/.local/share`.

**Source image:** `docs/assets/icon.png` (1024x1024 RGBA). Linux PNGs already exist in `packaging/linux/icons/hicolor`.

## Global Constraints

- CLAUDE.md rules: `clippy::pedantic`, no `unwrap`/`expect` outside tests, no new product dependency over 1 MB.
- `release.yml` keeps its exact-file-list checks: every new release file is added to the expected lists.
- The script is POSIX `sh`, checks the SHA-256 of what it downloads against the release `SHA256SUMS`, and never runs anything it downloaded besides installing the binary.

### Task 1: Windows exe icon

- [x] Generate `packaging/windows/duskterm.ico` (16 to 256 px) from `docs/assets/icon.png`
- [x] `apps/duskterm/build.rs` embeds it as icon resource ID 1 (what GPUI's `load_icon` loads) for Windows targets only
- [x] Builds on Linux unchanged; Windows target check passes

### Task 2: macOS app bundle

- [x] `packaging/macos/Info.plist` and `packaging/macos/DuskTerm.icns` (generated from `docs/assets/icon.png`)
- [x] The macOS release archive holds `DuskTerm.app`, `LICENSE`, `NOTICE.md`

### Task 3: Linux install script

- [x] Release tar.gz for Linux also holds `duskterm.desktop` and the hicolor icons
- [x] `packaging/linux/install.sh`: arch detection, download, SHA-256 check, system or user install
- [x] `release.yml` publishes `install.sh` as a release asset
- [x] Script tested in a container: as root, as a user with sudo, as a user without sudo

### Task 4: README install section

- [x] Linux, macOS and Windows instructions, including the unsigned-app notices
