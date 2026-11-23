# Phase 0 decisions and deferred items

## Decisions made during execution

Each line states the decision, the reason, and the cost if it is wrong.

- **Task 2:** added anon/file/GPU memory and command redaction beyond the plan — VmRSS is about 89% shared driver libraries here and public history must hold no user paths — if wrong, only extra report fields.
- **Task 2:** VmRSS stays the gate per approved spec even though Alacritty measures 270 MiB — changing a budget definition is the owner's decision — surfaced in final report.
- **Task 3:** scrollback result uses allocator live bytes, not RSS — it isolates the data structure from allocator and driver noise — real per-tab RSS must be rechecked in the GUI spike.
- **Task 4:** fixed harness treating a frame before ready as fatal, test frame_before_ready_keeps_waiting RED→GREEN — it blocked GPUI measurement — none.
- **Task 4:** vendored xattr 0.2.3 with ENODATA inside spikes/gui-gpui only — GPUI 0.2.2 does not build with current libc — a product adoption would need an upstream fix.
- **Task 5:** owner selected GPUI, iced dropped, budgets unchanged, RAM counting method still open — explicit owner decision — none.
- **Task 5:** use headless mutter for frame timing — desktop occlusion withholds frame callbacks and produced false 3 s stalls — headless startup is not comparable and stays desktop-measured.
- **Task 6:** bundle ships sources with a build script instead of binaries — GPUI compiles HLSL shaders only on a Windows host, so Linux cross-compilation fails — the owner needs a Rust toolchain on the Windows PC.
- **Task 7:** recommend raw embedding and per-row shaping with swash — raw is 22.55 MiB less private RSS for four styles, while cosmic-text buffers split "->" and "!=" at word breaks — costs 5 MB more binary.
- **Task 7:** CJK fallback is unverified — this machine has no font covering U+754C — must be checked before release.
- **Task 8:** guest written in WAT instead of a Rust WIT guest — avoids extra toolchain targets and exercises both runtimes identically — WIT bindgen remains unproven until Phase 7.
- **Task 8:** owner confirmed third-party WASM plugins stay in scope, implementation deferred to Phase 7 — explicit owner decision — none.
- **Task 10:** upgraded xtask zip from 2 to 9 instead of ignoring RUSTSEC advisories — security advisories must not be waived — none.
- **Task 10:** Phase 0 release builds tar.gz and zip only; AppImage, deb, rpm, dmg, MSI and code signing stay in Phase 8 — no product binary exists yet — release.yml must be extended before the first real release.
- **Task 10:** performance regression gate covers the binary budget only — no product runtime exists to baseline — Phase 1 must add the RSS, startup and latency gates.
- **Final:** row-capped history stays pending owner decision — it matches common terminal behavior but contradicts the plan's strict wording — wrong choice loses old lines on narrow resize.
- **Final:** reflow cost and cursor tracking deferred to the Phase 1 grid and recorded in ADR 0002 — spike code is throwaway — Phase 1 must not copy it.
- **Final:** results are not rerun for provenance; PROVENANCE.md records them and scale 2.0 stays unverified — rerunning does not change decisions now — budgets cannot be signed off yet.
- **Final:** old commit 4a74470 still contains a home-relative path — rewriting history needs owner approval — must be fixed before the repository goes public.

## Deferred minor review findings

- `01.2.3` passes the specified tag regex, and Cargo rejects that version at the version check.
- A tag pushed while CI is still running fails validation. Add a bounded wait or rerun it.
- `release.yml` restores a build cache for release artifacts. Remove it before real releases.
- `actions/checkout` keeps credentials by default. Set `persist-credentials: false`.
- CI's `cargo-deny` job does not cover the GPUI spike. The product dependency tree must be covered.
- The Task 7 ruling quotes 22.55 MiB. The committed `font.json` and ADR 0002 are authoritative.
- `Registry::new` accepts duplicate module ids.
