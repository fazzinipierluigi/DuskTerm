# Phase 0 open questions and risks

Ordered by what needs attention first. Evidence labels follow `docs/benchmarks/PLAN.md`.

## Owner decisions (2026-11-23)

1. **Name:** keep DuskTerm despite the active project `dusk-song/duskterm`. The collision risk is accepted.
2. **RAM:** count anonymous memory (`Anonymous` in `smaps_rollup`), with code pages reported beside it (owner, 2026-11-25). 35 MB is the target and may be raised after evaluation.
3. **Scrollback:** a row cap is accepted.
4. **Open budget:** cold start is 210 ms against 150 ms. Profile it in Phase 1.

## Technical risks

| Risk | Impact | Status | Mitigation |
|---|---|---|---|
| GPU memory on the office PC | Integrated GPU uses system RAM, and GPUI reports 110.3 MiB here | `measured` on Linux, `unverified` on Windows | Measure atlas sizing and the Windows bundle before Phase 1 ends |
| Latency budget | App work of 1.14 ms is a lower bound that omits GPU submission | Budget not proven | Timestamp at submission in Phase 1 |
| Scrollback row cap | Narrowing a full history loses the oldest rows | `measured` | Accepted by the owner |
| Reflow cost | One full-history resize costs 86-113 ms and 156 MiB transient heap | `measured` by review | Streaming or lazy reflow in Phase 1 |
| No Vulkan on Linux | GPUI panics at startup | `measured` | Detect failure and show a clear error. Document the software Vulkan path, which started in 10 of 10 lavapipe runs |
| WARP on Windows | Office PC fallback depends on it | `unverified` | Run the bundle's Office profile. Source suggests D3D11 adapter enumeration can select WARP |
| Windows build | GPUI compiles HLSL only on a Windows host | `measured` | Build on Windows CI and on the personal PC |
| Windows signing | SmartScreen or IT policy may block an unsigned MSI on the office PC | `unverified` | Get an Authenticode certificate or IT approval before Phase 8 |
| Accessibility | GPUI 0.2.2 has no accessibility layer | `measured` by source search | Track upstream. Assess a platform bridge before claiming accessibility |
| IME on Wayland, X11, Windows | CJK and dead-key input can break | GPUI support found, prototype `unverified` | Implement `InputHandler` in Phase 1 and test with fcitx5, IBus and Windows IME |
| Quake mode on Wayland | GPUI has no layer-shell or global hotkey support. GNOME does not offer wlr-layer-shell | `measured` by source search | Use native code per platform, with the GlobalShortcuts portal on Wayland. Accept a reduced mode on GNOME |
| Windows agent forwarding | Pageant and the OpenSSH named pipe use different transports | `unverified` | Spike both in Phase 4 against real agents |
| Custom grid compatibility | Reflow, selection, search and VT behavior are our responsibility | Spike passes 5 tests, `vttest` and `esctest` not run | Run `vttest` and `esctest` in Phase 1, use `alacritty_terminal` as a behavior oracle, and fuzz the parser boundary |
| Scrollback worst case | 2.77 MiB is live heap on one styled fixture, not RSS | `measured` | Recheck per-tab RSS in the product and add incompressible fixtures |
| CJK font fallback | This machine has no CJK font | `unverified` | Test with Noto CJK before release |
| Ligature shaping | `cosmic-text` buffers lose `->` and `!=` at word breaks | `measured` | Shape whole terminal runs with `swash` or HarfBuzz-compatible shaping |
| GPUI maintenance | Crate lags the Zed monorepo. `xattr` needed a local patch for current `libc` | `measured` | Pin versions, track upstream, and keep rendering behind `dt-render` |
| GPL contamination | Zed contains GPL and AGPL crates | Managed | Use Apache-2.0 crates only, enforced by `cargo-deny` |
| Workflows unproven on GitHub | Only Linux CI ran locally through `act`. `release.yml` publish was not run | `unverified` | Run a test tag after the owner creates the repository |

## Phase 1 open issues

- **Scrollback memory:** a full history adds 11.84 MiB against a 6 MB target.
- **GPU memory:** 110.3 MiB resident, about four times Alacritty. It matters on the office PC's integrated GPU and is the next memory target.
- **Vendored GPUI:** four patches must be reapplied on upgrades. See `vendor/gpui/DUSKTERM-PATCHES.md`.
- **Not tested:** real IME composition, Wayland keyboard input, Windows and macOS builds, `vttest` menus 3-12, `esctest`.
- **132-column mode:** DECCOLM is not supported.
- **Resize:** reflow runs on the UI thread.
- **Notifications:** implemented through `notify-send` on Linux only.

## Phase 2 open issues

- **Settings not applied yet:** font family, ligatures toggle, opacity, blur, cursor style and blink, word separator, bell and focus-follows-mouse are parsed only.
- **Missing UI:** raw config editor, context menu, tab color picker, close confirmation for running processes.
- **Unhandled default hotkeys:** `Ctrl-Shift-A`, `F`, `I`, `.`, `,` and `Ctrl-Alt-T` are consumed and do nothing.
- **Held chord:** a partial chord is lost if the user clicks a tab or the pane exits.
- **Session saves:** overlapping saves share one temporary path.
- **Processes that ignore hangup:** they outlive their tab and keep one reader thread until they exit.

## Phase 3 open issues

- **Module memory:** the Modules page shows a static estimate, not measured memory per module.
- **Registry edge cases, not reachable with the shipped module:** a dependency stays active if its dependent fails, a command can activate a module without a declared event, a hot-enabled `OnStartup` module waits for the next start, and `Drop` passes the wrong settings to `deactivate`.
- **Open picker:** a module picker stays usable if the module is disabled through a config reload.

## Phase 4 open issues

- **Binary budget:** raised to 35 MB by the owner on 2026-11-24, then to 60 MB on 2026-11-25 so the WASM host fits; the owner cares about RAM, not disk.
- **Not wired to the UI:** vault, Telnet, serial, SFTP browser and ZMODEM transfers.
- **Not tested against real systems:** OpenSSH servers, serial hardware, Telnet devices, Windows paths.
- **Passwords in memory:** the prompt keeps the password in plain strings until they are dropped.
- **Hosts in config:** a host containing whitespace could add a line to `known_hosts`.
- **Smaller defects:** Telnet window-size state after repeated DO/DONT, a serial writer thread after a stalled write, and a stale vault instance can replace a newer file.

## Phase 5 open issues

- **Not verified on real data:** the import ran only on generated fixtures. The owner's real Tabby config has not been read.
- **Sync is not usable yet:** no GitHub transport, no UI and no caller in the app.
- **Import gaps:** jump hosts, forwarding, proxies, login scripts, environment values and keys stored in the Tabby vault need manual setup.
- **Sync hardening before wiring:** snapshot before push, encrypt or trim snapshots, recover from a damaged base file, and lower the accepted KDF cost.
- **Import edge cases:** preview can migrate an old DuskTerm config, deeply nested YAML parses slowly, and edits made during a passphrase prompt are replaced (the backup keeps them).
- **Binary:** 28.68 MB with the import included.

## Phase 6 open issues

- **The AI module is not usable yet:** no real provider, chat panel or terminal host, and nothing in the app calls it.
- **The blocklist is best effort.** It catches common destructive forms, but shell syntax cannot be fully analyzed. Human approval and the read-only auto list are the real controls.
- **Prompt injection is reduced, not solved.** A model can still propose a harmful command after reading hostile output, and the user must read each approval.
- **`send_keys`:** a command split across several approved calls is not checked as a whole.
- **Redaction is best effort:** a token pattern wrapped across terminal lines is matched only when it is a known secret.
- **False blocks:** some safe commands are refused, such as `curl ... | python3 -m json.tool` and `find /etc -name x -exec cat {} +`.

## Tabby vault format

Verified from `tabby-core/src/services/vault.service.ts` at commit `467ce8e`:

- Stored fields: `version` (must be `1`), `contents` (base64), `keySalt` (hex), `iv` (hex).
- Key derivation: PBKDF2-HMAC-SHA512, 100,000 iterations, 8-byte salt, 32-byte key.
- Cipher: AES-256-CBC with a 16-byte IV. It has **no authentication tag**.
- Plaintext: JSON with `config` and `secrets`, where each secret has `type`, `key` and `value`.

`tabby-import` must read this format only to migrate. It must never write it, and imported secrets
must be re-encrypted with DuskTerm's authenticated vault. Tests need generated fixtures.
- **Unverified platform code:** GPUI patch 6 reads Tabby's keychain entries on macOS and Windows. It was never compiled or run there. Check it in the first macOS and Windows CI run.
