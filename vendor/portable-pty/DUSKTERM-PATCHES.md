# DuskTerm patches to portable-pty 0.9.0

portable-pty is MIT (`LICENSE.md`), from the WezTerm repository. Reapply these changes when
upgrading it. The `examples` directory and its `[[example]]` entries were removed from the
vendored copy.

1. **Suspended start on Windows:** `CommandBuilder::before_resume(hook)` (Windows only). With a
   hook, the ConPTY spawn in `win/psuedocon.rs` passes `CREATE_SUSPENDED` to `CreateProcessW`,
   calls the hook with the new process's handle, then resumes the main thread with
   `ResumeThread` (a failed resume terminates the process and returns the error). DuskTerm puts
   the process in its Job Object (memory limit) and sets its priority class there, so the limits
   apply before any of the child's code runs and cover every process it starts. Without a hook
   the spawn is unchanged. The hook is skipped by `serde_support`, compared by pointer and
   printed as `BeforeResume`.
2. **128 KiB ConPTY pipes:** `win/conpty.rs` creates the input and output pipes with
   `CreatePipe(.., PIPE_BUFFER)` (`pub fn pipe`, `PIPE_BUFFER` = 128 KiB) instead of
   `filedescriptor::Pipe::new`, whose size 0 gives the 4 KiB system default. With 4 KiB conhost
   blocks on a full pipe every 4 KiB until the reader has parsed what is there. `pipe` is public
   so a test can read the size back with `GetNamedPipeInfo`. Adds the `minwinbase` winapi feature.
3. **Bundled ConPTY from the exe directory only:** upstream `load_conpty` opened `conpty.dll`
   by bare name, so the DLL search path (current directory, `PATH`) could supply it. Now
   `win/psuedocon.rs` opens `conpty.dll` only by full path in `current_exe()`'s directory,
   after kernel32 as before; a DLL missing any of `CreatePseudoConsole`,
   `ResizePseudoConsole`, `ClosePseudoConsole` falls back to kernel32, and
   `DUSKTERM_CONPTY=system` forces kernel32. The three functions are still resolved once
   (`lazy_static`). The choice logic is in the new platform-independent `src/conpty_source.rs`
   (tested from `crates/dt-pty/tests/conpty_loader.rs`); `conpty_in_use()` in `lib.rs` says
   which one is loaded (`None` off Windows). `win::psuedocon` became `pub(crate)` for it.
