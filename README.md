<p align="center">
  <img src="docs/assets/web/icon-192.png" width="96" height="96" alt="DuskTerm icon: Dusk the raccoon wearing orange goggles and a dark beanie">
</p>

<h1 align="center">DuskTerm</h1>

<p align="center">A modular, memory-efficient desktop terminal emulator in Rust.</p>

<p align="center">
  <img src="docs/assets/web/mascot-720.webp" width="560" alt="Dusk, the DuskTerm mascot: a hacker raccoon in a binary-code hoodie typing among holographic terminal screens">
</p>

**Status:** 0.1.0, a first public preview. See the [changelog](CHANGELOG.md).

Licensed under the [MIT License](LICENSE). See [third-party notices](NOTICE.md).

## Install

Every release is on the [releases page](https://github.com/fazzinipierluigi/DuskTerm/releases).
The builds are not signed by Apple or Microsoft yet, so macOS and Windows warn the first time
DuskTerm starts.

### Linux

x86-64 and aarch64, with glibc 2.28 or newer (RHEL 8, Debian 10, Ubuntu 20.04 or newer), a
Vulkan driver, and Wayland or X11. Run one of:

```sh
curl -fsSL https://github.com/fazzinipierluigi/DuskTerm/releases/latest/download/install.sh | sh
wget -qO- https://github.com/fazzinipierluigi/DuskTerm/releases/latest/download/install.sh | sh
```

The script downloads the archive for your machine, checks its SHA-256 against the release's
`SHA256SUMS`, and installs DuskTerm with its menu entry and icon. As root, or through `sudo`
when it works, it installs for every user in `/usr/local`; otherwise it installs for you in
`~/.local`. Options go after `sh -s --`:

```sh
curl -fsSL https://github.com/fazzinipierluigi/DuskTerm/releases/latest/download/install.sh | sh -s -- --user
```

- `--user` installs in `~/.local` without asking for `sudo`.
- `--system` installs in `/usr/local` and fails without root privileges.
- `--uninstall` removes DuskTerm and keeps your settings in `~/.config/duskterm`.
- `--canary` installs the newest release, release candidates, alpha and beta builds included.
- `DUSKTERM_VERSION=0.1.0` before `sh` installs that release instead of the latest one.

Run the script again to update.

### macOS

macOS 10.15.7 or newer, Intel or Apple silicon.

1. Download
   [`duskterm-macos-universal.tar.gz`](https://github.com/fazzinipierluigi/DuskTerm/releases/latest/download/duskterm-macos-universal.tar.gz)
   and open it: Finder extracts `DuskTerm.app`.
2. Move `DuskTerm.app` to `Applications`.
3. The first time, macOS says it cannot check the app. Open **System Settings > Privacy &
   Security** and click **Open Anyway**, or run
   `xattr -dr com.apple.quarantine /Applications/DuskTerm.app` once.

To update, replace `DuskTerm.app` with the one from the new release.

### Windows

Windows 10 version 1809 or newer, x64 or Arm64.

1. Download
   [`duskterm-windows-x86_64.zip`](https://github.com/fazzinipierluigi/DuskTerm/releases/latest/download/duskterm-windows-x86_64.zip)
   or, on Arm,
   [`duskterm-windows-arm64.zip`](https://github.com/fazzinipierluigi/DuskTerm/releases/latest/download/duskterm-windows-arm64.zip).
2. Extract it to a folder of your own, for example `%LOCALAPPDATA%\Programs\DuskTerm`.
   Keep `conpty.dll` and `OpenConsole.exe` beside `duskterm.exe`.
3. Start `duskterm.exe`. If SmartScreen stops it, click **More info**, then **Run anyway**.

A folder named `data` beside `duskterm.exe` makes DuskTerm portable: its settings stay in that
folder.

### In-app updates

On Windows and on Linux x86-64 installed with `--user`, DuskTerm updates itself. In
**Settings > Application**, choose the update channel:

- **Stable** (the default): final releases only.
- **Canary**: also release candidates, alpha and beta builds.

Every update is checked against DuskTerm's signing keys before it is installed. Moving from
Canary back to Stable keeps the installed version until a stable release is newer.

### Checking a download

Each release has a `SHA256SUMS` file and GitHub build attestations:

```sh
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify duskterm-linux-x86_64.tar.gz --repo fazzinipierluigi/DuskTerm
```

## Acknowledgments

DuskTerm stands on the work of many open source projects. Thank you to:

- [Tabby](https://github.com/Eugeny/tabby): the functional and visual reference. Its hotkeys, color schemes and Italian translations are reused with attribution.
- [kitty](https://github.com/kovidgoyal/kitty): ideas for GPU rendering and performance (behavior only, no code).
- [iTerm2](https://github.com/gnachman/iTerm2): the idea behind the AI chat (behavior only, no code).
- [Alacritty](https://github.com/alacritty/alacritty): the speed yardstick for output throughput.
- [xterm.js](https://github.com/xtermjs/xterm.js): the reference for resize and reflow behavior.
- [Zed](https://github.com/zed-industries/zed): its GPUI framework draws DuskTerm's interface.
- [WezTerm](https://github.com/wezterm/wezterm): its `portable-pty` crate runs the shells.
- [Windows Terminal](https://github.com/microsoft/terminal): ConPTY and OpenConsole on Windows.
- [tmux](https://github.com/tmux/tmux): control mode, which DuskTerm speaks to show tmux windows as tabs.
- [OpenSSH](https://www.openssh.com/): the reference for SSH behavior and file formats.
- [vte](https://github.com/alacritty/vte): the escape sequence parser under DuskTerm's own grid.
- [russh](https://github.com/Eugeny/russh): the SSH implementation.
- [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono) and [Nerd Fonts](https://github.com/ryanoasis/nerd-fonts): the bundled font.
- [Tabler Icons](https://github.com/tabler/tabler-icons): the interface icons.
