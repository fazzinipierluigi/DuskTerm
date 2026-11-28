# Updater delivers the ConPTY bundle Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In-place updates on Windows also install the pinned `conpty.dll`, `OpenConsole.exe` and `LICENSE-ConPTY.txt` beside `duskterm.exe`.

**Architecture:** Extend the signed updater manifest with optional extra files per target; `crates/modules/updater` downloads and verifies every file before touching the install directory, then swaps each file (rename aside to `<name>.old`, move new in) with rollback of all files on any failure. The release workflow and `xtask` updater tooling publish the extra files in the manifest.

**Tech Stack:** Rust (`crates/modules/updater`: manifest.rs, check.rs, apply.rs), `xtask/src/updater.rs`, `.github/workflows/release.yml`.

**Spec:** owner decision "Updater manifest extension (2026-11-28)" in `docs/AUTONOMOUS-DECISIONS.md`; gap description in `docs/BACKLOG.md` "Updater: deliver the ConPTY bundle"; format in `docs/updater-manifest.md`.

## Global Constraints

- Manifests without extra files stay valid and behave exactly as today (older manifests, Linux/macOS targets).
- Older DuskTerm builds reading a new manifest must not break: check how they parse unknown keys; if they reject unknown keys, bump only what the format doc allows and say so.
- Every extra file: `url`, `sha256`, `size`; covered by the existing signature; size and hash checked before any swap.
- File names are plain names in the install directory: reject paths with separators, `..`, absolute paths, or names outside an allowlist (`conpty.dll`, `OpenConsole.exe`, `LICENSE-ConPTY.txt`).
- A running `OpenConsole.exe`/`duskterm.exe` is renamed, never overwritten; leftover `.old` files are cleaned at next start as the exe's already are.
- CLAUDE.md: `clippy::pedantic`, no `unwrap`/`expect` outside tests, `thiserror` in libraries, `anyhow` in apps, `tracing`; disabled updater costs nothing.

## Review Focus

- A manifest whose extra file fails hash/size leaves the install untouched (no partial swap).
- A swap failure on the 2nd file rolls back the 1st file and the exe.
- Path traversal / unexpected names in the manifest are rejected before download.
- Old manifest (no extra files) still updates exactly as before.
- Install from before the bundle (no conpty.dll present) gains the files.

---

### Task 1: Manifest, apply and release wiring

**Files:** `crates/modules/updater/src/{manifest,check,apply}.rs` and its tests, `docs/updater-manifest.md`, `xtask/src/updater.rs`, `.github/workflows/release.yml`, `docs/BACKLOG.md` (remove the entry), `docs/AUTONOMOUS-DECISIONS.md` (choices made).

- [x] **Step 1: Failing tests** for each Review Focus line plus manifest round-trip with and without extra files.
- [x] **Step 2: Implement** manifest extension, verify-all-then-swap with rollback, `.old` cleanup for extra files.
- [x] **Step 3: Publish** the extra files in the manifest from the release workflow / xtask for windows-x86_64 and windows-arm64, same pinned SHA-256 source.
- [x] **Step 4:** Docs: format doc, BACKLOG entry removed, decisions rows.
- [x] **Step 5:** Tests, Windows cross check, `verify.sh` → `verify: ok`; commit `feat(updater): deliver the ConPTY bundle with Windows updates`.
