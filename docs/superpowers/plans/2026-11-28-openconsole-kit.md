# OpenConsole kit (owner, 2026-11-28)

The owner asked for a bench kit that bundles OpenConsole, to see on the laptop whether the system conhost
behind ConPTY limits `cat` to about 1 MB/s. The owner also dropped the gnu kit: only the msvc-xwin build
ships from now on (it is the toolchain real Windows releases use; both builds gave the same numbers).

Owner approval: bundling `OpenConsole.exe` and `conpty.dll` (MIT, Microsoft, over 1 MB) in this kit.

Rules: CLAUDE.md applies (English code/commits, clippy::pedantic, no unwrap/expect outside tests, no push,
no `git stash`). Windows code passes the cross check (clean the affected crates in the shared target volume
first). Verify: `.superpowers/sdd/2026-11-26-pre-benchmark-realism/verify.sh`, commit only after `verify: ok`.
Record the owner decisions in `docs/AUTONOMOUS-DECISIONS.md`. Disabled path costs nothing: without
`conpty.dll` next to the exe the app behaves exactly as today.

### Task 1: Load a bundled ConPTY when present

- [x] Step 1: Failing tests: the ConPTY loader picks `conpty.dll` from the exe directory when it exists and falls back to kernel32 otherwise (or when the DLL lacks the entry points); `DUSKTERM_CONPTY=system` forces kernel32.
- [x] Step 2: Implement (`CreatePseudoConsole`, `ResizePseudoConsole`, `ClosePseudoConsole` resolved once; load only from the exe directory, never the search path).
- [x] Step 3: Bench telemetry reports which ConPTY was used (`conpty: bundled|system`) and the DLL version.
- [x] Step 4: Tests, Windows cross check, Wine run where possible (Wine run done with the Task 2 msvc build); commit `feat(windows): use a bundled ConPTY when shipped next to the exe`.

### Task 2: Kits

- [x] Step 1: Drop the gnu kit from the kit build scripts and docs.
- [x] Step 2: Fetch the official `Microsoft.Windows.Console.ConPTY` NuGet package (pinned version and SHA-256), extract the x64 `conpty.dll` and `OpenConsole.exe` with their MIT license file; never commit the binaries.
- [x] Step 3: Build `dist/duskterm-bench-kit-windows.zip` (msvc, system ConPTY) and `dist/duskterm-bench-kit-windows-openconsole.zip` (same binary plus the bundle); dry run on both shows the right `conpty` field.
- [x] Step 4: Commit the scripts and docs; report to the owner in Italian.
