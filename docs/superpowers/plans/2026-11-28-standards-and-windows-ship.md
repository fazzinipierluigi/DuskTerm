# Standard known_hosts, Linux measurements and Windows shipping Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Follow the OpenSSH standard for known hosts, warn about other known key types, measure Linux budgets on a quiet machine, ship OpenConsole with Windows, and fix the Windows kit so the next laptop run measures DuskTerm and not cmd.

**Architecture:** `dt-mod-ssh::KnownHosts` becomes an OpenSSH `known_hosts` reader/writer with a read-only second source (`~/.ssh/known_hosts`) and legacy fingerprint lines kept until upgraded. The Windows work touches `bench_pty.rs`, `bench/windows/run.ps1`, the startup probes and the GPUI Windows device code, and `xtask` packaging.

**Tech Stack:** Rust (russh 0.65, GPUI vendored, windows-rs), PowerShell kit script, cargo-xwin cross build in Docker.

**Spec:** owner decisions of 2026-11-28 in `docs/AUTONOMOUS-DECISIONS.md` ("Files with a standard format", "SSH known hosts", "Other key type already known", "OpenConsole in the product"); laptop findings in this conversation's analysis (`.private/benchmark_results/*2026-11-28*`, private, never commit).

## Global Constraints

- CLAUDE.md applies: English code and commits, `clippy::pedantic`, no `unwrap`/`expect` outside tests, `thiserror` in libraries, `anyhow` in apps, `tracing`, work on `develop`, no `git stash`.
- Verify with `.superpowers/sdd/2026-11-26-pre-benchmark-realism/verify.sh`; commit only after `verify: ok`.
- Windows code passes the cross check in `duskterm-wincross-gnu` (clean the affected crates in the shared target volume first).
- `export TMPDIR=$PWD/target/tmp` before scripts.
- DuskTerm never writes to `~/.ssh/known_hosts` or any file of another tool.
- Never commit `.private/`, `dist/`, or the ConPTY binaries.
- Push: the remote `origin` exists (owner's GitHub repo) but pushes need the owner's explicit OK.

## Review Focus

- Hashed hosts (`|1|salt|hash`) in `~/.ssh/known_hosts` must match; a reader that skips them re-asks trust for every host the user already trusts.
- `@revoked` lines in either file must refuse the key, never prompt to trust it; `@cert-authority` lines are ignored (CA trust is a known gap), not parsed as host keys.
- Non-default ports are `[host]:port`; port 22 is the bare host. A mismatch between write and read loses trust on every restart.
- A corrupt or unreadable `~/.ssh/known_hosts` must not block a connection that DuskTerm's own file trusts (log a warning, continue).
- A changed key found in `~/.ssh/known_hosts` is `Changed` (stop before credentials), exactly as one in DuskTerm's file.

---

### Task 1: OpenSSH known_hosts format

**Files:**
- Modify: `crates/modules/ssh/src/known_hosts.rs` (format, sources, migration; unit tests in the file)
- Modify: `apps/duskterm/src/ssh.rs:202` (`known_hosts_path`), callers in `ssh.rs`, `ssh_jump.rs`, `import.rs`
- Test: `crates/modules/ssh/tests/known_hosts_openssh.rs`

**Interfaces:**
- Produces: `HostKey { algorithm: String, fingerprint: String, public_key: Option<String> }` (`public_key` = the OpenSSH base64 blob, from russh's `PublicKey::public_key_base64()`); `KnownHosts::load_with_user(own: &Path, user: Option<&Path>) -> std::io::Result<Self>`; `HostKeyStatus` gains `Revoked`. Existing `status_of`, `conflicting`, `trust_key` keep their names.

- [x] **Step 1: Failing tests:** `writes_openssh_lines` (port 22 → `example.com ssh-ed25519 AAAA…`, port 2222 → `[example.com]:2222 ssh-ed25519 AAAA…`, file parses with `ssh-keygen -F` when the binary exists); `reads_hashed_hosts` (`|1|` HMAC-SHA1 line matches the host); `revoked_line_refuses`; `cert_authority_line_ignored`; `user_file_is_read_only` (trusting a new key leaves `~/.ssh/known_hosts` bytes identical); `legacy_fingerprint_line_upgrades_on_match` (old `host:port SHA256:… alg` line → full OpenSSH line after `trust_key` with a matching key); `tabby_import_fingerprints_still_match`; `corrupt_user_file_is_skipped`.
- [x] **Step 2: Run** `cargo test -p dt-mod-ssh known_hosts` → FAIL.
- [x] **Step 3: Implement** parsing/writing per `sshd(8)` "SSH_KNOWN_HOSTS FILE FORMAT" (comma-separated host patterns, `[host]:port`, `|1|` hashes, `@revoked`, `@cert-authority`, comments). Own-file writes stay atomic (`write_atomic`). Legacy lines and fingerprint-only entries live in the same file until upgraded, so no separate store; on load, own lines win over user-file lines for the same host and algorithm.
- [x] **Step 4: Wire** `load_with_user(&known_hosts_path(), dirs::home_dir().map(|h| h.join(".ssh/known_hosts")).as_deref())` at every load site; the Tabby import still writes fingerprint-only entries.
- [x] **Step 5: Run** tests + `verify.sh` → `verify: ok`.
- [x] **Step 6: Commit** `feat(ssh): OpenSSH known_hosts format, read ~/.ssh/known_hosts`.

### Task 2: Notice for another known key type

**Files:** `apps/duskterm/src/ssh.rs:626`, `apps/duskterm/src/ssh_jump.rs:289`, the trust prompt view, `crates/dt-core/i18n/` (en + it strings); tests next to the prompt model.

**Interfaces:** Consumes `KnownHosts::conflicting(host, port, key) -> Option<&str>` (or the algorithms list) from Task 1.

- [x] **Step 1: Failing test** `unknown_key_with_other_types_shows_notice`: stored `ssh-ed25519`, offered `ecdsa-sha2-nistp256` → the prompt model carries the notice naming the stored types (`ssh-ed25519`); offered key on a host with no keys → no notice. Cancel stays the default button.
- [x] **Step 2: Run** → FAIL. **Step 3: Implement** the notice text, English: "This server already has a trusted key of another type (ssh-ed25519). A new key type can mean the server was reconfigured, or that someone is intercepting the connection." Italian in the catalog.
- [x] **Step 4: Run** tests + `verify.sh`. **Step 5: Commit** `feat(ssh): warn when another key type is already trusted`.

### Task 3: Linux budget measurements on a quiet machine

The owner freed the machine on 2026-11-28. Check the load first (`uptime`; load under 2 else wait and say so). Frame timing in headless `mutter`, real keys through the Xvfb container in `spikes/baseline/`; nothing on the owner's visible desktop.

**Files:** Create `docs/benchmarks/linux-2026-11-28.md`; results JSON under `results/`.

- [x] **Step 1:** Cold start (≤ 150 ms), idle `Anonymous` and `Private_Clean` from `smaps_rollup` (≤ 35 MB), per tab (≤ 6 MB), idle CPU, latency (≤ 8 ms), 500 MB `cat` vs Alacritty (≤ 1.5×), binary size (≤ 60 MB), with the existing `xtask bench` / `spikes/baseline` tooling, 5 runs each, median and p95.
- [x] **Step 2:** Re-run `mcp_ui` 20 times on the quiet machine; record failures and, if any, the root cause.
- [x] **Step 3:** Write the results doc (budget, measured, pass/fail, load during the run). Commit `docs(bench): Linux budgets on a quiet machine`.

### Task 4: Windows kit measures DuskTerm, not cmd

**Files:** `apps/duskterm/src/bench_pty.rs:121`, `bench/windows/run.ps1` (pty probe ~line 802, cat phase), `bench/windows/dryrun/` sample, `apps/duskterm/tests/` for the command builder.

- [x] **Step 1: Failing test** `type_writer_passes_path_as_own_arg`: the `type` command spec is `cmd.exe` with args `["/c", "type", "<file>"]` (the current single arg `type "<file>"` is re-quoted by Rust's Windows argv escaping and cmd exits 1, as the laptop showed: 121–139 bytes, exit 1).
- [x] **Step 2: Implement**, run tests.
- [x] **Step 3:** `run.ps1`: add a `cat_bulk` step next to `cat` at every level that runs the same file in a pane through the PowerShell bulk writer `bench_pty.rs` uses; record `cat_bulk_ms`, `cat_bulk_throughput_mb_s` and the `cat_pty_*` stage counters under a `cat_bulk_` prefix. Also record the command's exit code for every probe and fail the probe when it is non-zero.
- [x] **Step 4:** Dry run in the PowerShell container: valid `duskterm-bench/1` with the new keys. Commit `fix(bench): type probe args and a bulk cat on Windows`.

### Task 5: Windows startup, split `gpu_device`

**Files:** `apps/duskterm/src/app.rs:93-98`, `vendor/gpui/src/platform/windows/directx_devices.rs`, `direct_write.rs`, `platform.rs`, `bench/windows/run.ps1` (`phases_definition`).

- [x] **Step 1:** Add probe marks inside the device creation: `dxgi_factory`, `adapters_enumerated`, `d3d_device`, `dcomp_device` (if any), `dwrite_factory`, `system_fonts`. GPUI is vendored, so marks go through a hook the app sets (no `dt-*` dependency in GPUI).
- [x] **Step 2:** Read the adapter choice code: if every adapter is created or queried (which wakes the NVIDIA dGPU on Optimus), pick the adapter by the window's monitor or `EnumAdapterByGpuPreference(DXGI_GPU_PREFERENCE_MINIMUM_POWER)` and create a device on that one only; keep the user override. Test with the existing fault-injection/adapter-choice tests.
- [x] **Step 3:** Defer anything in that phase not needed for the first frame (system font enumeration if it runs there).
- [x] **Step 4:** Windows cross check, Wine timing where meaningful. Commit `perf(windows): split and shorten DirectX device startup`.

### Task 6: Ship OpenConsole with the Windows product

**Files:** `xtask/src/main.rs`, `xtask/src/winkit.rs`, `xtask/src/release_check.rs`, `NOTICE.md`, `bench/windows/conpty/LICENSE-ConPTY.txt`, `docs/AUTONOMOUS-DECISIONS.md`.

- [x] **Step 1: Failing test** in xtask: the Windows bundle file list contains `duskterm.exe`, `conpty.dll`, `OpenConsole.exe`, `LICENSE-ConPTY.txt`; the bench kit includes the bundle by default; `--system-conpty` builds the plain variant for comparisons.
- [x] **Step 2: Implement** a `cargo xtask win-package` that writes `dist/duskterm-windows-x64.zip` (msvc build plus the pinned bundle) and make the bundle the default in `win-kit`; release check verifies SHA-256 of the pinned package and the license file.
- [x] **Step 3:** `NOTICE.md`: add Windows Terminal ConPTY/OpenConsole (MIT, Microsoft) with the license location.
- [x] **Step 4:** Rebuild `dist/duskterm-bench-kit-windows.zip` (bundled) and `dist/duskterm-bench-kit-windows-system.zip` (plain) with Tasks 4 and 5 in; dry runs show `conpty.used` = `bundled` and `system`. Commit `feat(windows): ship OpenConsole with the Windows package`.

### Task 7: Close

- [x] **Step 1:** Final whole-branch review, fix wave if needed, `verify.sh` → `verify: ok`.
- [x] **Step 2:** Record autonomous choices in `docs/AUTONOMOUS-DECISIONS.md`; report to the owner in Italian (Linux numbers, what to run on the laptop).

## After this plan (own plans, in this order)

1. Telnet, serial and ZMODEM UI (cores exist, `docs/BACKLOG.md`).
2. Public module API (WIT, guide, template, examples; `docs/BACKLOG.md`): needs a design first (brainstorming), since the API is a compatibility promise.
