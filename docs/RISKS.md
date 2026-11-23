# Phase 0 open questions and risks

Ordered by what needs attention first. Evidence labels follow `docs/benchmarks/PLAN.md`.

## Owner decisions (2026-11-23)

1. **Name:** keep DuskTerm despite the active project `dusk-song/duskterm`. The collision risk is accepted.
2. **RAM:** count private memory only. 35 MB is the target and may be raised after evaluation.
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

- **Memory:** idle private memory is 46.27 MiB and a full history adds 10.67 MiB. Optimize after product evaluation, as the owner decided.
- **Cold start:** 233 ms median, with outliers up to 661 ms. It needs profiling.
- **Ligatures:** GPUI's Linux shaping does not form `->` and `!=`. `=>`, `==`, `<=` and `>=` work.
- **Idle CPU:** 0.25% median against 0% for Alacritty. The source of the wakeups is not yet identified.
- **Not tested:** real IME composition, Wayland keyboard input, Windows and macOS builds, `vttest` menus 3-12, `esctest`.
- **132-column mode:** DECCOLM is not supported.
- **Resize:** reflow runs on the UI thread, so resizing with a full history can drop frames.
- **Notifications:** implemented through `notify-send` on Linux only.

## Tabby vault format

Verified from `tabby-core/src/services/vault.service.ts` at commit `467ce8e`:

- Stored fields: `version` (must be `1`), `contents` (base64), `keySalt` (hex), `iv` (hex).
- Key derivation: PBKDF2-HMAC-SHA512, 100,000 iterations, 8-byte salt, 32-byte key.
- Cipher: AES-256-CBC with a 16-byte IV. It has **no authentication tag**.
- Plaintext: JSON with `config` and `secrets`, where each secret has `type`, `key` and `value`.

`tabby-import` must read this format only to migrate. It must never write it, and imported secrets
must be re-encrypted with DuskTerm's authenticated vault. Tests need generated fixtures.
