# Third-party notices

- Tabby (MIT, Copyright (c) 2017 Tabby Developers) is the functional reference. Tabby default hotkeys, community color schemes, default color schemes, the 256-color palette generator and the Italian translations (`crates/dt-core/i18n/tabby-it-IT.po`) are reused with attribution.
- JetBrains Mono Nerd Font v3.5.1 (SIL OFL 1.1) is embedded from `assets/fonts`, with its `OFL.txt` and copyright notice.
- kitty (GPL-3.0) and iTerm2 (GPL-2.0) inspire behavior only. No code from them is copied or translated.
- Tabler Icons (MIT, Copyright (c) 2020-2026 Paweł Kuna) are embedded from `apps/duskterm/assets/icons`, with their `LICENSE`.
- The auto sudo password prompt patterns and login script behavior follow Tabby's `tabby-auto-sudo-password` and `tabby-terminal` (MIT).
- Windows Terminal ConPTY and OpenConsole (MIT, Copyright (c) Microsoft Corporation) ship with the Windows package as `conpty.dll` and `OpenConsole.exe`, taken from the official `Microsoft.Windows.Console.ConPTY` NuGet package (pinned by version and SHA-256 in `xtask/src/winkit.rs`, never committed). The license text goes in the package as `LICENSE-ConPTY.txt`; the source copy is `bench/windows/conpty/LICENSE-ConPTY.txt`.
